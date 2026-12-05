//! Desktop-rendered Library pictures, read by key and pruned on insertion.
use super::{Body, Client, HttpError, HttpState, Method, Request, Response, StatusCode, header};
use axum::http::HeaderValue;
use parking_lot::Mutex;
use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::Arc,
    time::SystemTime,
};

pub(super) const UPLOAD_PREFIX: &str = "/internal/library-previews/";
const BODY_LIMIT: usize = 1024 * 1024;
const CACHE_LIMIT: u64 = 32 * 1024 * 1024;
const FORMATS: [(&str, &str); 2] = [("jpg", "image/jpeg"), ("png", "image/png")];
static WRITES: Mutex<()> = Mutex::new(());

pub(super) async fn route(
    state: Arc<HttpState>,
    request: Request<Body>,
) -> Result<Response, HttpError> {
    let path = request.uri().path();
    let (key, upload) = match *request.method() {
        Method::GET => (path.strip_prefix("/library/previews/"), false),
        Method::PUT => (path.strip_prefix(UPLOAD_PREFIX), true),
        _ => return Err(not_found()),
    };
    let key = key.ok_or_else(not_found)?;
    let admin = request
        .extensions()
        .get::<Client>()
        .is_some_and(|client| client.local && client.admin);
    if upload && !admin {
        return Err(HttpError::public(
            403,
            "forbidden",
            "Preview upload is local only.",
        ));
    }
    if !valid_key(key) {
        return Err(HttpError::public(
            400,
            "invalid_preview_key",
            "Invalid preview key.",
        ));
    }
    let key = key.to_owned();
    let root = state
        .output_data
        .as_ref()
        .map(|data| data.join("library-previews"));
    if upload {
        put(root, key, request).await
    } else {
        get(root.ok_or_else(not_found)?, key).await
    }
}

async fn put(
    root: Option<PathBuf>,
    key: String,
    request: Request<Body>,
) -> Result<Response, HttpError> {
    let mime = request
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok());
    let ext = FORMATS
        .iter()
        .find_map(|&(ext, format)| (mime == Some(format)).then_some(ext))
        .ok_or_else(|| {
            HttpError::public(
                415,
                "unsupported_media_type",
                "Expected a JPEG or PNG preview.",
            )
        })?;
    let bytes = super::read_body_with_limit(request.into_body(), BODY_LIMIT).await?;
    let root = root.ok_or(HttpError::Internal)?;
    tokio::task::spawn_blocking(move || store(&root, &key, ext, &bytes))
        .await
        .map_err(|_| HttpError::Internal)?
        .map_err(|_| HttpError::Internal)?;
    let mut response = Response::new(Body::empty());
    *response.status_mut() = StatusCode::NO_CONTENT;
    Ok(response)
}

async fn get(root: PathBuf, key: String) -> Result<Response, HttpError> {
    let found = tokio::task::spawn_blocking(move || {
        FORMATS.into_iter().find_map(|(ext, mime)| {
            fs::read(root.join(format!("{key}.{ext}")))
                .ok()
                .map(|bytes| (mime, bytes))
        })
    })
    .await
    .map_err(|_| HttpError::Internal)?;
    let (mime, bytes) = found.ok_or_else(not_found)?;
    let mut response = Response::new(Body::from(bytes));
    for (name, value) in [
        (header::CONTENT_TYPE, mime),
        (
            header::CACHE_CONTROL,
            "private, max-age=31536000, immutable",
        ),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
    ] {
        response
            .headers_mut()
            .insert(name, HeaderValue::from_static(value));
    }
    Ok(response)
}

fn store(root: &Path, key: &str, ext: &str, bytes: &[u8]) -> io::Result<()> {
    let _write = WRITES.lock();
    fs::create_dir_all(root)?;
    let destination = root.join(format!("{key}.{ext}"));
    let temporary = root.join(format!(".{key}-{}", uuid::Uuid::new_v4()));
    let result = fs::write(&temporary, bytes).and_then(|()| {
        evict(root, key, bytes.len() as u64)?;
        fs::rename(&temporary, &destination)
    });
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

fn evict(root: &Path, key: &str, incoming: u64) -> io::Result<()> {
    let mut entries = Vec::new();
    let mut size = incoming;
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        let path = entry.path();
        let saved = path.file_stem().and_then(|name| name.to_str());
        let extension = path.extension().and_then(|ext| ext.to_str());
        let preview = saved.is_some_and(|stem| stem != key && valid_key(stem))
            && FORMATS.iter().any(|&(ext, _)| extension == Some(ext));
        if !preview {
            continue;
        }
        let meta = entry.metadata()?;
        if meta.is_file() {
            size += meta.len();
            entries.push((
                meta.modified().unwrap_or(SystemTime::UNIX_EPOCH),
                path,
                meta.len(),
            ));
        }
    }
    if size > CACHE_LIMIT {
        entries.sort_unstable_by_key(|(modified, _, _)| *modified);
        for (_, path, len) in entries {
            fs::remove_file(path)?;
            size -= len;
            if size <= CACHE_LIMIT {
                break;
            }
        }
    }
    Ok(())
}

fn valid_key(key: &str) -> bool {
    key.len() == 64
        && key
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn not_found() -> HttpError {
    HttpError::public(404, "not_found", "Preview not found.")
}
