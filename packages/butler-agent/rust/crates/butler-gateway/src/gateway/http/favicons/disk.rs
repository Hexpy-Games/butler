//! No startup scan, hit writes or index. Eviction only accompanies insertion.
//! A site's no-icon answer is an empty `.miss` file, kept for a day so restarts
//! don't ask the site again; an unreachable site is never written.
use super::{Icon, fetch::ICON_LIMIT};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

const MISS: &str = "miss";
const EXTENSIONS: [&str; 6] = ["png", "ico", "gif", "jpg", "webp", MISS];

pub(in crate::gateway::http) fn key(host: &str) -> String {
    format!("{:x}", Sha256::digest(host.as_bytes()))
}

/// `Some(None)` is a remembered no-icon answer.
pub(super) fn load(root: &Path, host: &str) -> Option<Option<Icon>> {
    read(root, host, false)
}

pub(super) fn stored(root: &Path, host: &str) -> Option<Icon> {
    read(root, host, true).flatten()
}

fn read(root: &Path, host: &str, ignore_age: bool) -> Option<Option<Icon>> {
    let key = key(host);
    for ext in EXTENSIONS {
        let path = root.join(format!("{key}.{ext}"));
        let Ok(meta) = fs::metadata(&path) else {
            continue;
        };
        let lifetime = Duration::from_hours(if ext == MISS { 24 } else { 720 });
        if !meta.is_file()
            || meta.len() > ICON_LIMIT as u64
            || (!ignore_age && meta.modified().ok()?.elapsed().ok()? > lifetime)
        {
            continue;
        }
        if ext == MISS {
            return Some(None);
        }
        let mut bytes = Vec::new();
        fs::File::open(path)
            .ok()?
            .take((ICON_LIMIT + 1) as u64)
            .read_to_end(&mut bytes)
            .ok()?;
        return Icon::new(bytes).map(Some);
    }
    None
}

/// Stores an icon, or a no-icon answer when `icon` is `None`.
pub(super) fn store(root: &Path, host: &str, icon: Option<&Icon>) -> std::io::Result<()> {
    if matches!(load(root, host), Some(Some(_))) {
        return Ok(());
    }
    let (bytes, ext) = icon.map_or((&[][..], MISS), |icon| (&icon.bytes[..], icon.ext));
    write(root, &key(host), bytes, ext, &EXTENSIONS, 5 * 1024 * 1024)
}

pub(in crate::gateway::http) fn write(
    root: &Path,
    key: &str,
    bytes: &[u8],
    ext: &str,
    extensions: &[&str],
    max_size: u64,
) -> std::io::Result<()> {
    if bytes.len() as u64 > max_size {
        return Ok(());
    }
    fs::create_dir_all(root)?;
    // Remove stale formats and answers for this host; a fetch is the only writer.
    for stale in extensions {
        let path = root.join(format!("{key}.{stale}"));
        if path.exists() {
            fs::remove_file(path)?;
        }
    }
    let mut entries = entries(root, extensions)?;
    entries.sort_by_key(|(_, _, modified)| *modified);
    let mut size: u64 = entries.iter().map(|(_, size, _)| size).sum();
    let mut count = entries.len();
    for (path, len, _) in entries {
        if count < 500 && size + bytes.len() as u64 <= max_size {
            break;
        }
        fs::remove_file(path)?;
        size = size.saturating_sub(len);
        count -= 1;
    }
    let temporary = root.join(format!(".{key}-{}", uuid::Uuid::new_v4()));
    let destination = root.join(format!("{key}.{ext}"));
    let result = fs::write(&temporary, bytes).and_then(|()| fs::rename(&temporary, destination));
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

fn entries(root: &Path, extensions: &[&str]) -> std::io::Result<Vec<(PathBuf, u64, SystemTime)>> {
    Ok(fs::read_dir(root)?
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let path = entry.path();
            let filename = path.file_name()?.to_str()?;
            let final_icon = path
                .file_stem()
                .and_then(|name| name.to_str())
                .is_some_and(|name| {
                    name.len() == 64
                        && name.bytes().all(|b| b.is_ascii_hexdigit())
                        && path
                            .extension()
                            .and_then(|ext| ext.to_str())
                            .is_some_and(|ext| extensions.contains(&ext))
                });
            // A crash can leave an atomic-write temporary; it also counts toward the bounds.
            let orphan = filename
                .strip_prefix('.')
                .and_then(|name| name.split_once('-'))
                .is_some_and(|(key, id)| {
                    key.len() == 64
                        && key.bytes().all(|b| b.is_ascii_hexdigit())
                        && uuid::Uuid::parse_str(id).is_ok()
                });
            if !final_icon && !orphan {
                return None;
            }
            let meta = entry.metadata().ok()?;
            meta.is_file().then(|| {
                (
                    path,
                    meta.len(),
                    meta.modified().unwrap_or(SystemTime::UNIX_EPOCH),
                )
            })
        })
        .collect::<Vec<_>>())
}
