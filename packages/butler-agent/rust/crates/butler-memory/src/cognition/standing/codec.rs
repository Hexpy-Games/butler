use std::{io, path::Path};

use serde::{Deserialize, Serialize};

use super::{PREFIX, Pass, SERVED_FROM, Sheet, VERSION};
use crate::cognition::{SealedText, read_sealed_text, write_sealed_text};

#[derive(Serialize, Deserialize)]
struct Marker {
    v: u8,
    through_at: String,
    through_id: String,
    sources: u64,
    #[serde(default)]
    pass: Option<Pass>,
    model: String,
    updated_at: String,
}

/// The page in `path` and its marker version; an absent or older-than-served
/// file reads as an empty page of version 0.
pub(super) fn read(data_root: &Path, generation: &Path, path: &Path) -> io::Result<(Sheet, u8)> {
    let memory_root = generation
        .parent()
        .and_then(Path::parent)
        .ok_or_else(|| io::Error::other("Missing memory root"))?;
    let content = match read_sealed_text(data_root, memory_root, path)? {
        SealedText::Missing => return Ok((Sheet::default(), 0)),
        SealedText::Text(content) => content,
        SealedText::Locked => return Err(io::Error::other("standing page locked")),
    };
    if !content.starts_with(PREFIX) {
        return Ok((Sheet::default(), 0));
    }
    let (line, text) = content
        .split_once('\n')
        .ok_or_else(|| io::Error::other("Invalid standing marker"))?;
    let marker = line
        .strip_prefix(PREFIX)
        .and_then(|s| s.strip_suffix(" -->"))
        .ok_or_else(|| io::Error::other("Invalid standing marker"))?;
    let marker: Marker = serde_json::from_str(marker).map_err(io::Error::other)?;
    if marker.v < SERVED_FROM {
        return Ok((Sheet::default(), 0));
    }
    Ok((
        Sheet {
            through_at: marker.through_at,
            through_id: marker.through_id,
            sources: marker.sources,
            pass: marker.pass,
            text: text.to_owned(),
        },
        marker.v,
    ))
}

/// Atomically replaces `path` with a private file in the same directory.
pub(super) fn write_file(
    data_root: &Path,
    path: &Path,
    sheet: &Sheet,
    model: &str,
) -> io::Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::other("Invalid page path"))?;
    butler_platform::secure_fs::create_private_dir_all(parent)?;
    let marker = serde_json::to_string(&Marker {
        v: VERSION,
        through_at: sheet.through_at.clone(),
        through_id: sheet.through_id.clone(),
        sources: sheet.sources,
        pass: sheet.pass.clone(),
        model: model.into(),
        updated_at: chrono::Utc::now().to_rfc3339(),
    })
    .map_err(io::Error::other)?;
    let body = format!("{PREFIX}{marker} -->\n{}", sheet.text);
    if !write_sealed_text(data_root, path, &body)? {
        return Err(io::Error::other("standing page locked"));
    }
    Ok(())
}
