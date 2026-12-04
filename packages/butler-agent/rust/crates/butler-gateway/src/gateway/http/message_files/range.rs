use axum::{
    body::Body,
    http::{HeaderMap, header},
};
use tokio::io::{AsyncReadExt, AsyncSeekExt, SeekFrom};
use tokio_util::io::ReaderStream;

use super::HttpError;

pub(in crate::gateway::http) enum ByteRange {
    Full,
    Part { start: u64, end: u64 },
    Unsatisfiable,
}

pub(super) fn requested(headers: &HeaderMap, size: u64) -> ByteRange {
    let mut values = headers.get_all(header::RANGE).iter();
    let Some(value) = values.next().and_then(|value| value.to_str().ok()) else {
        return ByteRange::Full;
    };
    if values.next().is_some() || headers.contains_key(header::IF_RANGE) {
        return ByteRange::Full;
    }
    let Some((unit, spec)) = value.split_once('=') else {
        return ByteRange::Full;
    };
    if !unit.eq_ignore_ascii_case("bytes") || spec.contains(',') {
        return ByteRange::Full;
    }
    let Some((start, end)) = spec.trim().split_once('-') else {
        return ByteRange::Full;
    };
    let parse = |part: &str| {
        if part.is_empty() {
            Some(None)
        } else if part.bytes().all(|byte| byte.is_ascii_digit()) {
            part.parse::<u64>().ok().map(Some)
        } else {
            None
        }
    };
    let (Some(start), Some(end)) = (parse(start), parse(end)) else {
        return ByteRange::Full;
    };
    match (start, end) {
        (None, None) => ByteRange::Full,
        (None, Some(suffix)) => {
            if suffix == 0 || size == 0 {
                ByteRange::Unsatisfiable
            } else {
                ByteRange::Part {
                    start: size.saturating_sub(suffix),
                    end: size - 1,
                }
            }
        }
        (Some(start), end) => {
            if end.is_some_and(|end| end < start) {
                ByteRange::Full
            } else if start >= size {
                ByteRange::Unsatisfiable
            } else {
                ByteRange::Part {
                    start,
                    end: end.unwrap_or(size - 1).min(size - 1),
                }
            }
        }
    }
}

/// Use `Body::from_stream` because an exact-size body lets `signed_urls::decorate_response` rewrite stored JSON.
pub(in crate::gateway::http) async fn stream(
    content: std::fs::File,
    start: u64,
    length: u64,
) -> Result<Body, HttpError> {
    let mut file = tokio::fs::File::from_std(content);
    file.seek(SeekFrom::Start(start))
        .await
        .map_err(|_| HttpError::Internal)?;
    Ok(Body::from_stream(ReaderStream::with_capacity(
        file.take(length),
        64 * 1024,
    )))
}
