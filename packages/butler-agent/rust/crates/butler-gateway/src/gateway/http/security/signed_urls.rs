//! Signed, short-lived URLs for message files, which `<img>` elements and
//! the App's artifact viewer fetch without an Authorization header.
//!
//! Every JSON object with `"url": "/message-files/<id>"` in an authenticated
//! response (JSON bodies and live-event data) gains
//! `"signed_url": "/message-files/<id>?expires=<unix seconds>&signature=<mac>"`.
//! A valid, unexpired signature authorizes `GET` of that one path and nothing
//! else. Signing happens at the HTTP boundary, so stored events never carry a
//! signature that would be stale on replay.

use axum::body::{Body, Bytes, HttpBody, to_bytes};
use axum::http::header;
use axum::response::Response;
use serde_json::Value;

use super::SigningKey;
use crate::gateway::http::{HttpError, error::error_response};

/// A signature may name an expiry this far past `now + TTL` (clock steps).
const MAX_CLOCK_SKEW_SECONDS: u64 = 60;
const FILE_ROUTE_PREFIX: &str = "/message-files/";
const SIGNED_URL_FIELD: &str = "signed_url";
/// Bodies without this byte string have nothing to sign.
const JSON_MARKER: &[u8] = b"\"/message-files/";
const ASSET_MARKER: &[u8] = b"\"/message-assets/";
/// Larger JSON bodies are passed through unsigned.
const MAX_DECORATED_BODY_BYTES: u64 = 32 * 1024 * 1024;

/// Signs and verifies message-file URLs with the gateway signing key.
pub(in crate::gateway::http) struct ResourceSigner {
    key: SigningKey,
    ttl_seconds: u64,
}

impl ResourceSigner {
    pub(in crate::gateway::http) fn new(key: SigningKey, ttl_seconds: u64) -> Self {
        Self { key, ttl_seconds }
    }

    /// `path?expires=..&signature=..`, valid for the configured lifetime.
    pub(in crate::gateway::http) fn sign(&self, path: &str, now: u64) -> String {
        let expires = now.saturating_add(self.ttl_seconds);
        let signature = self.key.mac(&message(path, expires));
        format!("{path}?expires={expires}&signature={signature}")
    }

    /// Whether `query` carries an unexpired signature for `GET path`.
    pub(in crate::gateway::http) fn verify(
        &self,
        path: &str,
        query: Option<&str>,
        now: u64,
    ) -> bool {
        if !is_file_path(path) {
            return false;
        }
        let (mut expires, mut signature) = (None, None);
        for (name, value) in url::form_urlencoded::parse(query.unwrap_or_default().as_bytes()) {
            match name.as_ref() {
                "expires" if expires.is_none() => expires = value.parse::<u64>().ok(),
                "signature" if signature.is_none() => signature = Some(value.into_owned()),
                _ => {}
            }
        }
        let (Some(expires), Some(signature)) = (expires, signature) else {
            return false;
        };
        let latest = now.saturating_add(self.ttl_seconds.saturating_add(MAX_CLOCK_SKEW_SECONDS));
        expires >= now && expires <= latest && self.key.verify(&message(path, expires), &signature)
    }

    /// Adds `signed_url` beside every message-file `url` of a JSON response.
    pub(in crate::gateway::http) async fn decorate_response(
        &self,
        response: Response,
        now: u64,
        application: &dyn crate::gateway::GatewayApplication,
    ) -> Response {
        let is_json = response
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .is_some_and(|value| value.starts_with("application/json"));
        let size = response.body().size_hint().exact();
        let Some(size) = size.filter(|size| is_json && *size <= MAX_DECORATED_BODY_BYTES) else {
            return response;
        };
        let (mut parts, body) = response.into_parts();
        let Ok(bytes) = to_bytes(body, usize::try_from(size).unwrap_or(usize::MAX)).await else {
            return error_response(&HttpError::Internal);
        };
        let Some(decorated) = self.decorate_bytes(&bytes, now) else {
            return Response::from_parts(parts, Body::from(bytes));
        };
        let Ok(decorated) = project_bytes(application, &decorated).await else {
            return error_response(&HttpError::Internal);
        };
        parts.headers.remove(header::CONTENT_LENGTH);
        Response::from_parts(parts, Body::from(decorated))
    }

    /// The same for one live-event chunk (`id: N\ndata: <json>\n\n`).
    pub(in crate::gateway::http) fn decorate_event_chunk(&self, chunk: Bytes, now: u64) -> Bytes {
        let Some((head, json)) = split_event_chunk(&chunk) else {
            return chunk;
        };
        let Some(decorated) = self.decorate_bytes(json, now) else {
            return chunk;
        };
        let mut output = Vec::with_capacity(head.len() + decorated.len() + 2);
        output.extend_from_slice(head);
        output.extend_from_slice(&decorated);
        output.extend_from_slice(b"\n\n");
        Bytes::from(output)
    }

    /// The re-serialized JSON when it names a message file, otherwise `None`.
    fn decorate_bytes(&self, json: &[u8], now: u64) -> Option<Vec<u8>> {
        if ![JSON_MARKER, ASSET_MARKER, b"\"img_".as_slice()]
            .iter()
            .any(|marker| json.windows(marker.len()).any(|window| window == *marker))
        {
            return None;
        }
        let mut value: Value = serde_json::from_slice(json).ok()?;
        self.decorate_value(&mut value, now);
        serde_json::to_vec(&value).ok()
    }

    fn decorate_value(&self, value: &mut Value, now: u64) {
        match value {
            Value::Array(items) => {
                for item in items {
                    self.decorate_value(item, now);
                }
            }
            Value::Object(object) => {
                for child in object.values_mut() {
                    self.decorate_value(child, now);
                }
                if let Some(id) = object
                    .get("img")
                    .and_then(Value::as_str)
                    .filter(|id| super::super::assets::valid_id(id))
                {
                    object.insert(
                        "image_url".to_owned(),
                        Value::String(self.sign(&format!("/message-assets/{id}"), now)),
                    );
                }
                let signed = object
                    .get("url")
                    .and_then(Value::as_str)
                    .filter(|url| is_file_path(url))
                    .map(|url| self.sign(url, now));
                if let Some(signed) = signed {
                    object.insert(SIGNED_URL_FIELD.to_owned(), Value::String(signed));
                }
            }
            _ => {}
        }
    }
}

pub(super) async fn project_bytes(
    application: &dyn crate::gateway::GatewayApplication,
    bytes: &[u8],
) -> Result<Vec<u8>, HttpError> {
    if !bytes.windows(5).any(|w| w == b"\"img\"")
        && !bytes.windows(16).any(|w| w == b"/message-assets/")
    {
        return Ok(bytes.to_vec());
    }
    let value = serde_json::from_slice(bytes).map_err(|_| HttpError::Internal)?;
    let value = application
        .assets(crate::gateway::AppAssetCommand::Project { value })
        .await?;
    serde_json::to_vec(&value).map_err(|_| HttpError::Internal)
}

pub(super) async fn project_chunk(
    application: &dyn crate::gateway::GatewayApplication,
    chunk: Bytes,
) -> Result<Bytes, HttpError> {
    let Some((head, json)) = split_event_chunk(&chunk) else {
        return Ok(chunk);
    };
    if !json.windows(5).any(|w| w == b"\"img\"")
        && !json.windows(16).any(|w| w == b"/message-assets/")
    {
        return Ok(chunk);
    }
    let json = project_bytes(application, json).await?;
    let mut output = head.to_vec();
    output.extend(json);
    output.extend(b"\n\n");
    Ok(Bytes::from(output))
}

/// Whether `path` names one message file or collected image.
pub(in crate::gateway::http) fn is_file_path(path: &str) -> bool {
    if path.strip_prefix("/message-assets/").is_some_and(|suffix| {
        let mut parts = suffix.split('/');
        parts.next().is_some_and(super::super::assets::valid_id)
            && parts
                .next()
                .is_none_or(|p| matches!(p, "meta" | "versions"))
            && parts.next().is_none()
    }) {
        return true;
    }
    path.strip_prefix(FILE_ROUTE_PREFIX)
        .and_then(|id| id.strip_prefix("file-"))
        .is_some_and(|uuid| {
            uuid.len() == 36
                && uuid
                    .bytes()
                    .all(|byte| byte.is_ascii_hexdigit() || byte == b'-')
        })
}

fn message(path: &str, expires: u64) -> String {
    format!("butler.signed-resource.v1\nGET\n{path}\n{expires}")
}

/// `(b"id: N\ndata: ", json)` of a live-event chunk.
fn split_event_chunk(chunk: &[u8]) -> Option<(&[u8], &[u8])> {
    if let Some(json) = chunk
        .strip_prefix(b"data: ")
        .and_then(|body| body.strip_suffix(b"\n\n"))
    {
        return Some((b"data: ", json));
    }
    const DATA: &[u8] = b"\ndata: ";
    let body = chunk.strip_suffix(b"\n\n")?;
    let start = body.windows(DATA.len()).position(|window| window == DATA)? + DATA.len();
    let (head, json) = body.split_at(start);
    (head.starts_with(b"id: ") && !json.contains(&b'\n')).then_some((head, json))
}
