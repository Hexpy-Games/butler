//! Capability-only content origin: never dispatches an API route or authenticates cookies.
mod capability;
mod headers;
pub(super) mod message_file;
pub(super) mod preview;
mod referer;
pub(super) mod remote;
use super::{HttpError, HttpState, error::error_response};
use crate::gateway::GatewayApplicationError;
use axum::{
    Router,
    body::Body,
    extract::State,
    http::{Method, Request, StatusCode, header},
    response::Response,
    routing::any,
};
use butler_runtime::outputs::OutputStore;
use std::{
    io::{Read, Seek, SeekFrom},
    net::SocketAddr,
    sync::Arc,
};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;

pub(super) const OUTPUT_CHUNK: u64 = 3 * 1024 * 1024;

pub(super) fn router(state: Arc<HttpState>) -> Router {
    Router::new().fallback(any(dispatch)).with_state(state)
}

pub(super) fn spawn(listener: TcpListener, state: Arc<HttpState>, closed: CancellationToken) {
    let router = router(state.clone());
    drop(tokio::spawn(async move {
        let _ = axum::serve(
            listener,
            router.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .with_graceful_shutdown(closed.cancelled_owned())
        .await;
        state.background_commands.shutdown();
    }));
}
pub(super) fn port(state: &HttpState) -> Option<u16> {
    state.remote.content_addr().map(|address| address.port())
}
fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}
fn refused() -> HttpError {
    HttpError::public(
        403,
        "output_capability_refused",
        "Output link is invalid or expired.",
    )
}
fn store(state: &HttpState) -> Result<OutputStore, HttpError> {
    state
        .output_data
        .as_deref()
        .map(OutputStore::new)
        .ok_or_else(|| HttpError::public(503, "outputs_unavailable", "Outputs unavailable."))
}
fn host(headers: &axum::http::HeaderMap) -> Result<&str, HttpError> {
    let mut values = headers.get_all(header::HOST).iter();
    match (values.next(), values.next()) {
        (Some(value), None) => value.to_str().map_err(|_| refused()),
        _ => Err(refused()),
    }
}
fn content_host(state: &HttpState, value: &str) -> bool {
    let Ok(authority) = value.parse::<axum::http::uri::Authority>() else {
        return false;
    };
    let name = authority.host().trim_matches(['[', ']']);
    let remote = state.remote.snapshot();
    remote
        .exposure
        .content_hosts
        .iter()
        .any(|h| h.eq_ignore_ascii_case(value))
        || (port(state).is_some_and(|port| authority.port_u16() == Some(port))
            && (name == "localhost"
                || name
                    .parse::<std::net::IpAddr>()
                    .is_ok_and(|ip| ip.is_loopback())
                || remote.lan_authorities.iter().any(|h| {
                    h.parse::<axum::http::uri::Authority>()
                        .is_ok_and(|a| a.host() == authority.host())
                })))
}
async fn dispatch(State(state): State<Arc<HttpState>>, request: Request<Body>) -> Response {
    let (result, preview) = if request
        .extensions()
        .get::<super::listeners::TunnelPeer>()
        .is_none()
        && !content_host(&state, host(request.headers()).unwrap_or(""))
    {
        (Err(refused()), false)
    } else if request.uri().path().starts_with("/__o/") {
        (serve(&state, request).await, false)
    } else if let Some(result) = referer::redirect(&state, &request) {
        (result, false)
    } else {
        (preview::serve(state.clone(), request).await, true)
    };
    let mut response = result.unwrap_or_else(|e| error_response(&e));
    response
        .headers_mut()
        .extend(headers::build(&state, preview));
    if response
        .extensions_mut()
        .remove::<message_file::Preview>()
        .is_some()
    {
        headers::sandbox_file(&state, &mut response);
    }
    response
}
async fn serve(state: &HttpState, request: Request<Body>) -> Result<Response, HttpError> {
    let (parts, _) = request.into_parts();
    if parts
        .extensions
        .get::<super::listeners::TunnelPeer>()
        .is_none()
        && !content_host(state, host(&parts.headers)?)
    {
        return Err(refused());
    }
    if parts.method != Method::GET {
        return Err(HttpError::public(404, "not_found", "Route not found."));
    }
    let path = parts
        .uri
        .path()
        .strip_prefix("/__o/")
        .ok_or_else(|| HttpError::public(404, "not_found", "Route not found."))?;
    let (cap, path) = path.split_once('/').ok_or_else(refused)?;
    let token = state.security.token().ok_or_else(refused)?;
    let (id, revision) = capability::verify(&token, port(state).ok_or_else(refused)?, cap, now())
        .ok_or_else(refused)?;
    if let Some(rest) = id.strip_prefix("remote.") {
        return remote::serve(state, rest, revision, path).await;
    }
    if let Some(id) = id.strip_prefix("message-file-") {
        return message_file::serve(state, id, revision, path).await;
    }
    let decoded = decode_path(path)?;
    let outputs = store(state)?;
    let file = decoded.clone();
    let file = tokio::task::spawn_blocking(move || outputs.open_content(&id, revision, &file))
        .await
        .map_err(|_| refused())?
        .map_err(|_| refused())?;
    let stream = tokio_util::io::ReaderStream::new(tokio::fs::File::from_std(file));
    let mut response = Response::new(Body::from_stream(stream));
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        axum::http::HeaderValue::from_static(mime(&decoded)),
    );
    Ok(response)
}
fn decode_path(path: &str) -> Result<String, HttpError> {
    // A URL parser performs percent decoding without treating '+' as a space.
    let decoded: String = url::form_urlencoded::parse(
        format!(
            "p={}",
            path.replace('+', "%2B")
                .replace('&', "%26")
                .replace('=', "%3D")
        )
        .as_bytes(),
    )
    .next()
    .map(|(_, v)| v.into_owned())
    .ok_or_else(refused)?;
    if decoded
        .split('/')
        .any(|p| p.is_empty() || p == "." || p == "..")
        || decoded.contains(['\\', '\0'])
    {
        return Err(refused());
    }
    Ok(decoded)
}
fn mime(path: &str) -> &'static str {
    match path
        .rsplit('.')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "html" | "htm" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "woff2" => "font/woff2",
        "woff" => "font/woff",
        "ttf" => "font/ttf",
        "wasm" => "application/wasm",
        "webmanifest" => "application/manifest+json",
        "ico" => "image/x-icon",
        "txt" => "text/plain; charset=utf-8",
        "mp4" => "video/mp4",
        "mp3" => "audio/mpeg",
        "pdf" => "application/pdf",
        _ => "application/octet-stream",
    }
}
pub(super) async fn content(
    state: Arc<HttpState>,
    request: Request<Body>,
) -> Result<Response, HttpError> {
    if request.method() != Method::GET {
        return Err(HttpError::public(404, "not_found", "Route not found."));
    }
    let missing = || HttpError::public(404, "output_not_found", "Output not found.");
    let id = request
        .uri()
        .path()
        .strip_prefix("/outputs/")
        .and_then(|s| s.strip_suffix("/content"))
        .ok_or_else(missing)?
        .to_owned();
    let mut params = super::query(request.uri());
    let number = |name: &str| {
        params
            .get(name)
            .map(|v| v.parse::<u64>())
            .transpose()
            .map_err(|_| HttpError::public(400, "invalid_request", "Invalid request."))
    };
    let selected = number("revision")?;
    let offset = number("offset")?.unwrap_or(0);
    let outputs = store(&state)?;
    let (outputs, id, output) = tokio::task::spawn_blocking(move || {
        let output = outputs.read(&id)?;
        std::io::Result::Ok((outputs, id, output))
    })
    .await
    .map_err(|_| missing())?
    .map_err(|_| missing())?;
    let rev = output
        .revisions
        .iter()
        .rev()
        .find(|r| selected.is_none_or(|v| v == r.revision))
        .ok_or_else(missing)?;
    let Some(path) = params.remove("path") else {
        return super::json(
            StatusCode::OK,
            crate::gateway::protocol::ApiEnvelope {
                protocol_version: crate::gateway::protocol::APP_PROTOCOL_VERSION,
                data: serde_json::json!({"revision":rev.revision,"revisions":output.revisions.iter().map(|r|r.revision).collect::<Vec<_>>(),"entry":rev.entry}),
            },
        );
    };
    let revision = rev.revision;
    let bytes =
        tokio::task::spawn_blocking(move || read_chunk(&outputs, &id, revision, &path, offset))
            .await
            .map_err(|_| missing())?
            .map_err(|_| missing())?;
    Response::builder()
        .header(header::CONTENT_TYPE, "application/octet-stream")
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
        .header(header::CACHE_CONTROL, "no-store")
        .body(Body::from(bytes))
        .map_err(|_| HttpError::Internal)
}

fn read_chunk(
    outputs: &OutputStore,
    id: &str,
    revision: u64,
    path: &str,
    offset: u64,
) -> std::io::Result<Vec<u8>> {
    let mut file = outputs.open_content(id, revision, path)?;
    file.seek(SeekFrom::Start(offset))?;
    let mut bytes = Vec::new();
    file.take(OUTPUT_CHUNK).read_to_end(&mut bytes)?;
    Ok(bytes)
}

pub(super) async fn view(
    state: Arc<HttpState>,
    request: Request<Body>,
) -> Result<Response, HttpError> {
    if request.method() != Method::GET {
        return Err(HttpError::public(404, "not_found", "Route not found."));
    }
    let id = request
        .uri()
        .path()
        .strip_prefix("/outputs/")
        .and_then(|s| s.strip_suffix("/view"))
        .ok_or_else(refused)?
        .to_owned();
    let outputs = store(&state)?;
    let output = tokio::task::spawn_blocking(move || outputs.read(&id))
        .await
        .map_err(|_| refused())?
        .map_err(|_| refused())?;
    let selected = super::query(request.uri())
        .get("revision")
        .and_then(|s| s.parse::<u64>().ok());
    let rev = output
        .revisions
        .iter()
        .rev()
        .find(|r| selected.is_none_or(|v| v == r.revision))
        .ok_or_else(refused)?;
    signed_view(
        &state,
        &request,
        &output.output_id,
        rev.revision,
        &rev.entry,
        output.revisions.iter().map(|r| r.revision).collect(),
    )
}

pub(super) fn signed_view(
    state: &HttpState,
    request: &Request<Body>,
    id: &str,
    revision: u64,
    entry: &str,
    revisions: Vec<u64>,
) -> Result<Response, HttpError> {
    let port = port(state).ok_or_else(refused)?;
    let origin = view_origin(state, request, port)?;
    let token = state.security.token().ok_or_else(refused)?;
    let cap = capability::sign(&token, port, id, revision, now());
    let base = origin.as_deref().unwrap_or("http://tunnel.invalid");
    let mut url = url::Url::parse(&format!("{base}/__o/{cap}/")).map_err(|_| refused())?;
    url.path_segments_mut()
        .map_err(|()| refused())?
        .pop_if_empty()
        .extend(entry.split('/'));
    let url = if origin.is_some() {
        url.as_str()
    } else {
        &url[url::Position::BeforePath..]
    };
    super::json(
        StatusCode::OK,
        crate::gateway::protocol::ApiEnvelope {
            protocol_version: crate::gateway::protocol::APP_PROTOCOL_VERSION,
            data: serde_json::json!({"url":url,"revision":revision,"revisions":serde_json::Value::from(revisions)}),
        },
    )
}

pub(super) fn admit_ui_frames(state: &HttpState, response: &mut Response) {
    let Some(policy) = response
        .headers()
        .get("content-security-policy")
        .and_then(|h| h.to_str().ok())
    else {
        return;
    };
    if policy != super::static_ui::CONTENT_SECURITY_POLICY {
        return;
    }
    let policy = format!("{policy}; {}", headers::ui_frames(state));
    if let Ok(value) = axum::http::HeaderValue::from_str(&policy) {
        response
            .headers_mut()
            .insert("content-security-policy", value);
    }
}

fn view_origin(
    state: &HttpState,
    request: &Request<Body>,
    port: u16,
) -> Result<Option<String>, HttpError> {
    if request
        .extensions()
        .get::<super::listeners::TunnelPeer>()
        .is_some()
    {
        return Ok(None);
    }
    let headers = request.headers();
    let authority = host(headers)?
        .parse::<axum::http::uri::Authority>()
        .map_err(|_| refused())?;
    let name = authority.host().trim_matches(['[', ']']);
    let remote = state.remote.snapshot();
    let forwarded = headers.contains_key("forwarded")
        || headers
            .keys()
            .any(|h| h.as_str().starts_with("x-forwarded-"));
    let local = !forwarded
        && (name == "localhost"
            || name
                .parse::<std::net::IpAddr>()
                .is_ok_and(|ip| ip.is_loopback())
            || remote.lan_authorities.iter().any(|h| {
                h.parse::<axum::http::uri::Authority>()
                    .is_ok_and(|a| a.host() == authority.host())
            }));
    let origin = if local {
        format!("http://{}:{port}", authority.host())
    } else {
        let content = remote.exposure.content_hosts.first().ok_or_else(|| {
            HttpError::public(409, "content_host_required", "Set a content host.")
        })?;
        if remote.exposure.allowed_hosts.iter().any(|h| h == content) {
            return Err(refused());
        }
        format!("https://{content}")
    };
    Ok(Some(origin))
}

/// Host checks always use the loopback content origin, never a caller URL.
pub(super) async fn check_view(
    state: &HttpState,
    args: &serde_json::Value,
) -> Result<serde_json::Value, HttpError> {
    let id = args["output_id"].as_str().ok_or_else(refused)?.to_owned();
    let outputs = store(state)?;
    let output = tokio::task::spawn_blocking(move || outputs.read(&id))
        .await
        .map_err(|_| refused())?
        .map_err(|_| refused())?;
    let session = args["session_id"].as_str().ok_or_else(refused)?;
    // A chat may check only what it lists. A child session is no chat and is
    // compared with the stored name.
    match state.application.list_artifacts(session.to_owned()).await {
        Ok(listed)
            if listed
                .iter()
                .any(|artifact| artifact.id == output.output_id) => {}
        Err(GatewayApplicationError::Public { code, .. })
            if code == "session_not_found" && session == output.session_id => {}
        _ => return Err(refused()),
    }
    let rev = output.revisions.last().ok_or_else(refused)?;
    let token = state.security.token().ok_or_else(refused)?;
    let port = port(state).ok_or_else(refused)?;
    let cap = capability::sign(&token, port, &output.output_id, rev.revision, now());
    let mut url =
        url::Url::parse(&format!("http://127.0.0.1:{port}/__o/{cap}/")).map_err(|_| refused())?;
    url.path_segments_mut()
        .map_err(|()| refused())?
        .pop_if_empty()
        .extend(rev.entry.split('/'));
    Ok(serde_json::json!({"url":url.to_string(),"revision":rev.revision}))
}
