//! Exact App project-source snapshot bytes; no live project or workspace lookup.

use std::fs::File;
use std::io::Read;
use std::path::Path;

use sha2::{Digest, Sha256};

use super::{ContextError, ContextResult};
use crate::context::ContextCode;

const MAX_SOURCE_BYTES: u64 = 10 * 1024 * 1024;

pub(super) fn read(
    data_root: &Path,
    file_id: &str,
    size_bytes: u64,
    sha256: &str,
) -> ContextResult<Vec<u8>> {
    if !valid_file_id(file_id) || size_bytes > MAX_SOURCE_BYTES {
        return Err(unavailable());
    }
    let path = data_root.join("app-server/message-files").join(file_id);
    let mut file = open_snapshot(&path).map_err(|source| unavailable().with_source(source))?;
    let metadata = file
        .metadata()
        .map_err(|source| unavailable().with_source(source))?;
    if !metadata.is_file() || metadata.len() != size_bytes {
        return Err(unavailable());
    }
    let mut bytes = Vec::with_capacity(usize::try_from(size_bytes).unwrap_or(usize::MAX));
    file.by_ref()
        .take(MAX_SOURCE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|source| unavailable().with_source(source))?;
    if bytes.len() as u64 != size_bytes || format!("{:x}", Sha256::digest(&bytes)) != sha256 {
        return Err(ContextError::new(
            ContextCode::SourceSnapshotChanged,
            "The admitted project source snapshot changed.",
        ));
    }
    Ok(bytes)
}

fn valid_file_id(value: &str) -> bool {
    value.strip_prefix("file-").is_some_and(|suffix| {
        !suffix.is_empty()
            && suffix
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
    })
}

fn open_snapshot(path: &Path) -> std::io::Result<File> {
    butler_platform::secure_fs::open_read_no_follow(path)
}

fn unavailable() -> ContextError {
    ContextError::new(
        ContextCode::SourceUnavailable,
        "Project source snapshot unavailable",
    )
}
