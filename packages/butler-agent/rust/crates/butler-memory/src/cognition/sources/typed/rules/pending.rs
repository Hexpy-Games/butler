//! Classify the single rule intent before handing it to readers or recovery.
use super::{CognitionResult, failure_source, sha256, transaction::Intent};
use std::{fs, io::ErrorKind, path::Path};

pub(super) enum Pending {
    Absent,
    Change(Box<Intent>),
    Damaged(Vec<u8>),
}

pub(super) fn read(root: &Path) -> CognitionResult<Pending> {
    let bytes = match fs::read(root.join("pending.json")) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Pending::Absent),
        Err(error) => return Err(failure_source(error)),
    };
    if let Ok(intent) = serde_json::from_slice::<Intent>(&bytes)
        && sha256(intent.text.as_bytes()) == intent.entry.content_hash
    {
        return Ok(Pending::Change(Box::new(intent)));
    }
    Ok(Pending::Damaged(bytes))
}
