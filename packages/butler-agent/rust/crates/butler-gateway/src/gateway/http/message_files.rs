//! Multipart upload and original-file HTTP responses over the App owner.

mod mime;
pub(super) mod range;

use std::sync::Arc;

use axum::{
    body::Body,
    extract::{FromRequest, Multipart, multipart::MultipartError},
    http::{HeaderMap, HeaderValue, Method, Request, StatusCode, header},
    response::Response,
};
use bytes::BytesMut;
use serde_json::json;

use super::{
    HttpError, HttpState, MAX_REQUEST_BODY_SIZE, error_response, json, read_body_with_limit,
};
use crate::gateway::message_file_store::media_mime;
use crate::gateway::protocol::{APP_PROTOCOL_VERSION, ApiEnvelope};
use crate::gateway::{AppFileDownload, AppFileUpload};
use butler_core::public_text::trim_js_whitespace;
use range::ByteRange;

// Retain one extra byte to preserve App's size-error ordering after owner checks.
// The rest of the multipart body is still parsed, but never retained as a file.
const UPLOAD_RETAIN_BYTES: usize = 10 * 1024 * 1024 + 1;

pub(super) async fn route(
    state: Arc<HttpState>,
    request: Request<Body>,
) -> Result<Response, HttpError> {
    if request.uri().path().starts_with("/message-assets/") {
        return super::assets::route(state, request).await;
    }
    if request.method() == Method::POST {
        let _upload = state
            .uploads
            .acquire()
            .await
            .map_err(|_| HttpError::Internal)?;
        let upload = parse_upload(request).await?;
        let file = state.application.upload_message_file(upload).await?;
        return json(
            StatusCode::CREATED,
            ApiEnvelope {
                protocol_version: APP_PROTOCOL_VERSION,
                data: json!({"file": file}),
            },
        );
    }
    if let Some(encoded) = request
        .uri()
        .path()
        .strip_prefix("/message-files/")
        .and_then(|id| id.strip_suffix("/view"))
    {
        let id = decode_file_id(encoded)?;
        let file = state.application.message_file_metadata(id).await?;
        return super::content::message_file::view(&state, &request, &file);
    }
    let encoded = request
        .uri()
        .path()
        .strip_prefix("/message-files/")
        .filter(|value| !value.is_empty() && !value.contains('/'))
        .ok_or_else(not_found)?;
    let id = decode_file_id(encoded)?;
    let (parts, _) = request.into_parts();
    serve_file(&state, &parts.headers, id).await
}

async fn serve_file(
    state: &HttpState,
    headers: &HeaderMap,
    id: String,
) -> Result<Response, HttpError> {
    let AppFileDownload {
        file,
        content,
        size,
    } = state.application.download_message_file(id).await?;
    let (status, start, length, content_range) = match range::requested(headers, size) {
        ByteRange::Full => (StatusCode::OK, 0, size, None),
        ByteRange::Part { start, end } => (
            StatusCode::PARTIAL_CONTENT,
            start,
            end - start + 1,
            Some(format!("bytes {start}-{end}/{size}")),
        ),
        ByteRange::Unsatisfiable => {
            let mut response = error_response(&HttpError::public(
                416,
                "range_not_satisfiable",
                "Requested range is not available.",
            ));
            response
                .headers_mut()
                .insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
            response.headers_mut().insert(
                header::CONTENT_RANGE,
                format!("bytes */{size}")
                    .parse()
                    .map_err(|_| HttpError::Internal)?,
            );
            return Ok(response);
        }
    };
    let mime = media_mime(&file.mime_type, &file.safe_name).unwrap_or(&file.mime_type);
    let rendering = FileRendering::of(mime);
    let mut response = Response::new(range::stream(content, start, length).await?);
    *response.status_mut() = status;
    if let Some(content_range) = content_range {
        response.headers_mut().insert(
            header::CONTENT_RANGE,
            content_range.parse().map_err(|_| HttpError::Internal)?,
        );
    }
    for (name, value) in [
        (header::CONTENT_TYPE, rendering.content_type().to_owned()),
        (header::CONTENT_LENGTH, length.to_string()),
        (header::ACCEPT_RANGES, "bytes".to_owned()),
        (header::CONTENT_DISPOSITION, disposition(&file.safe_name)),
        (header::CACHE_CONTROL, "no-store".to_owned()),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_owned()),
    ] {
        response
            .headers_mut()
            .insert(name, value.parse().map_err(|_| HttpError::Internal)?);
    }
    if let FileRendering::Sandboxed(_) = rendering {
        response.headers_mut().insert(
            header::CONTENT_SECURITY_POLICY,
            HeaderValue::from_static(SANDBOXED_FILE_POLICY),
        );
    }
    Ok(response)
}

/// Opened in a browser, a message file must never run as a page of the
/// gateway origin, where its script would carry the browser-session cookie
/// and pass the Origin allowlist. `sandbox` gives the document an opaque
/// origin with scripts, forms and plugins off; `default-src 'none'` blocks
/// every subresource. Images still display and HTML renders inert.
const SANDBOXED_FILE_POLICY: &str = "sandbox; default-src 'none'";
const PDF_MIME: &str = "application/pdf";

/// How a browser may render a stored message file.
#[derive(Debug, PartialEq, Eq)]
enum FileRendering<'a> {
    /// Exactly `application/pdf`, served under that canonical type: the
    /// browser's PDF viewer never runs the file as a page of the gateway
    /// origin, and the sandbox policy would disable it (it is a plugin).
    Pdf,
    /// Every other stored type (an upload keeps the client's Content-Type),
    /// served as stored under [`SANDBOXED_FILE_POLICY`].
    Sandboxed(&'a str),
}

impl<'a> FileRendering<'a> {
    fn of(stored_mime: &'a str) -> Self {
        if stored_mime.trim().eq_ignore_ascii_case(PDF_MIME) {
            Self::Pdf
        } else {
            Self::Sandboxed(stored_mime)
        }
    }

    fn content_type(&self) -> &'a str {
        match self {
            Self::Pdf => PDF_MIME,
            Self::Sandboxed(stored) => stored,
        }
    }
}

pub(super) async fn parse_upload(request: Request<Body>) -> Result<AppFileUpload, HttpError> {
    // Request.formData also accepts URL-encoded forms, which cannot contain a File.
    if request
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| {
            value
                .split(';')
                .next()
                .unwrap_or("")
                .trim()
                .eq_ignore_ascii_case("application/x-www-form-urlencoded")
        })
    {
        read_body_with_limit(request.into_body(), MAX_REQUEST_BODY_SIZE).await?;
        return Err(file_required());
    }
    let mut form = Multipart::from_request(request, &())
        .await
        .map_err(|_| invalid_multipart())?;
    let mut file_seen = false;
    let mut session_seen = false;
    let mut file = None;
    let mut owner_session_id = None;
    let mut copied = false;
    while let Some(mut field) = form.next_field().await.map_err(multipart_error)? {
        if field.name() == Some("file") && !file_seen {
            file_seen = true;
            let name = field.file_name().map(str::to_owned);
            let mime_type = field.content_type().map(str::to_owned).or_else(|| {
                name.as_deref()
                    .and_then(mime::inferred_content_type)
                    .map(str::to_owned)
            });
            let mut bytes = BytesMut::new();
            while let Some(chunk) = field.chunk().await.map_err(multipart_error)? {
                if name.is_some() {
                    let keep = chunk.len().min(UPLOAD_RETAIN_BYTES - bytes.len());
                    bytes.extend_from_slice(&chunk[..keep]);
                }
            }
            if let Some(name) = name {
                file = Some((name, mime_type, bytes.freeze()));
            }
        } else if field.name() == Some("session_id") && !session_seen {
            session_seen = true;
            if field.file_name().is_none() {
                let value = field.text().await.map_err(multipart_error)?;
                let value = trim_js_whitespace(&value);
                if !value.is_empty() {
                    owner_session_id = Some(value.to_owned());
                }
            } else {
                while field.chunk().await.map_err(multipart_error)?.is_some() {}
            }
        } else if field.name() == Some("copy") && field.file_name().is_none() {
            copied = field.text().await.map_err(multipart_error)? == "true";
        } else {
            while field.chunk().await.map_err(multipart_error)?.is_some() {}
        }
    }
    let (name, mime_type, bytes) = file.ok_or_else(file_required)?;
    Ok(AppFileUpload {
        browser_tab: None,
        owner_session_id,
        name,
        mime_type,
        bytes,
        copied,
    })
}

fn disposition(name: &str) -> String {
    let source = if name.is_empty() { "attachment" } else { name };
    let mut fallback = String::new();
    for character in source.chars() {
        let character = if (' '..='~').contains(&character) && !matches!(character, '"' | '\\') {
            character
        } else {
            '_'
        };
        if character != '_' || !fallback.ends_with('_') {
            fallback.push(character);
        }
    }
    let fallback: String = fallback.trim().chars().take(160).collect();
    let fallback = if fallback.bytes().any(|byte| byte.is_ascii_alphanumeric()) {
        fallback.as_str()
    } else {
        "attachment"
    };
    let mut encoded = String::new();
    for byte in name.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.!~".contains(&byte) {
            encoded.push(char::from(byte));
        } else {
            use std::fmt::Write;
            // Writing to a String cannot fail.
            let _ = write!(&mut encoded, "%{byte:02X}");
        }
    }
    format!("inline; filename=\"{fallback}\"; filename*=UTF-8''{encoded}")
}

pub(super) fn decode_percent_encoded(encoded: &str) -> Result<String, HttpError> {
    let mut decoded = Vec::with_capacity(encoded.len());
    let mut input = encoded.bytes();
    while let Some(byte) = input.next() {
        if byte == b'%' {
            let high = char::from(input.next().ok_or(HttpError::Internal)?)
                .to_digit(16)
                .ok_or(HttpError::Internal)?;
            let low = char::from(input.next().ok_or(HttpError::Internal)?)
                .to_digit(16)
                .ok_or(HttpError::Internal)?;
            decoded.push(u8::try_from(high * 16 + low).unwrap_or(u8::MAX));
        } else {
            decoded.push(byte);
        }
    }
    String::from_utf8(decoded).map_err(|_| HttpError::Internal)
}

pub(super) fn decode_file_id(encoded: &str) -> Result<String, HttpError> {
    let value = decode_percent_encoded(encoded)?;
    if value.len() != 41
        || value
            .get(..5)
            .is_none_or(|prefix| !prefix.eq_ignore_ascii_case("file-"))
        || !value[5..]
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() || byte == b'-')
    {
        return Err(not_found());
    }
    Ok(value)
}

#[expect(
    clippy::needless_pass_by_value,
    reason = "map_err/iterator adapter taking owned values"
)]
pub(super) fn multipart_error(error: MultipartError) -> HttpError {
    if error.status() == StatusCode::PAYLOAD_TOO_LARGE {
        HttpError::PayloadTooLarge
    } else {
        invalid_multipart()
    }
}
pub(super) fn invalid_multipart() -> HttpError {
    HttpError::public(
        400,
        "invalid_multipart",
        "File upload must be multipart form data.",
    )
}
pub(super) fn file_required() -> HttpError {
    HttpError::public(400, "file_required", "A file field is required.")
}
fn not_found() -> HttpError {
    HttpError::public(404, "message_file_not_found", "Message file was not found.")
}
