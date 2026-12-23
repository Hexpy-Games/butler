use super::super::HttpState;
use axum::http::{HeaderMap, HeaderValue};

pub(super) fn build(state: &HttpState, preview: bool) -> HeaderMap {
    let remote = state.remote.snapshot();
    let mut ancestors = vec!["app://butler".to_owned()];
    for host in state
        .remote
        .primary()
        .into_iter()
        .flat_map(|address| [address.to_string(), format!("localhost:{}", address.port())])
        .chain(remote.lan_authorities)
        .chain(remote.exposure.allowed_hosts)
    {
        let Ok(host) = crate::gateway::normalize_allowed_host(&host) else {
            continue;
        };
        ancestors.extend([format!("http://{host}"), format!("https://{host}")]);
    }
    let connect_src = if preview {
        "'self' http://localhost:* http://127.0.0.1:* ws://localhost:* ws://127.0.0.1:*"
    } else {
        "'self'"
    };
    let csp = format!(
        "frame-ancestors {}; default-src 'self' 'unsafe-inline' 'unsafe-eval' data: blob: https:; connect-src {connect_src}; form-action 'self'; base-uri 'self'; object-src 'none'",
        ancestors.join(" ")
    );
    let mut headers = HeaderMap::new();
    if let Ok(value) = HeaderValue::from_str(&csp) {
        headers.insert("content-security-policy", value);
    }
    for (name, value) in [
        ("referrer-policy", "same-origin"),
        ("x-content-type-options", "nosniff"),
        ("cross-origin-opener-policy", "same-origin"),
        ("cache-control", "no-store"),
    ] {
        headers.insert(name, HeaderValue::from_static(value));
    }
    headers
}

/// The UI document must admit its separate output origin, never an API frame.
pub(super) fn ui_frames(state: &HttpState) -> String {
    let Some(port) = super::port(state) else {
        return "frame-src 'self'".to_owned();
    };
    let remote = state.remote.snapshot();
    let mut origins = vec![
        format!("http://127.0.0.1:{port}"),
        format!("http://localhost:{port}"),
        format!("http://[::1]:{port}"),
    ];
    for host in remote.lan_authorities {
        if let Ok(authority) = host.parse::<axum::http::uri::Authority>() {
            origins.push(format!("http://{}:{port}", authority.host()));
        }
    }
    origins.extend(
        remote
            .exposure
            .content_hosts
            .iter()
            .map(|host| format!("https://{host}")),
    );
    format!("frame-src 'self' {}", origins.join(" "))
}

/// Top-level previews retain the content origin sandbox, without gateway privileges.
pub(super) fn sandbox_file(state: &HttpState, response: &mut axum::response::Response) {
    let fallback = build(state, false);
    let policy = response
        .headers()
        .get("content-security-policy")
        .and_then(|value| value.to_str().ok())
        .or_else(|| {
            fallback
                .get("content-security-policy")
                .and_then(|value| value.to_str().ok())
        })
        .unwrap_or("frame-ancestors 'none'");
    let policy = HeaderValue::from_str(&format!(
        "{policy}; sandbox allow-scripts allow-same-origin"
    ))
    .unwrap_or_else(|_| {
        HeaderValue::from_static("frame-ancestors 'none'; sandbox allow-scripts allow-same-origin")
    });
    response
        .headers_mut()
        .insert("content-security-policy", policy);
}
