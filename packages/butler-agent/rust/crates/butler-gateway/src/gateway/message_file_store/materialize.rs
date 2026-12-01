//! Read every candidate before installing responder files, as the source does.

use std::{
    collections::HashSet,
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
};

use sha2::{Digest, Sha256};

use super::{names, path::AllowedPaths};
use crate::gateway::{
    AppIdentityClock, ArtifactFileCandidate, ArtifactMaterializationRequest,
    ArtifactMaterializationResult, GatewayApplicationError, MaterializedResponderFile,
};

const MAX_BYTES: u64 = 10 * 1024 * 1024;
const MAX_FILES: usize = 12;

struct PendingFile {
    origin_path: Option<String>,
    staged: PathBuf,
    title: Option<String>,
    source_label: Option<String>,
    deliverable: bool,
    name: names::SafeName,
    mime: String,
    kind: &'static str,
    size: u64,
    digest: String,
}

struct Staging(Option<PathBuf>);
impl Drop for Staging {
    fn drop(&mut self) {
        if let Some(path) = &self.0 {
            let _ = fs::remove_dir_all(path);
        }
    }
}

pub(super) fn run(
    root: &Path,
    data: &Path,
    clock: &dyn AppIdentityClock,
    request: &ArtifactMaterializationRequest,
) -> Result<ArtifactMaterializationResult, GatewayApplicationError> {
    let paths =
        AllowedPaths::new(data, &request.allowed_roots, &request.file_grants).map_err(internal)?;
    let mut seen = HashSet::new();
    let mut keys: HashSet<Vec<u16>> = request
        .existing_content_keys
        .iter()
        .map(|key| key.encode_utf16().collect())
        .collect();
    let mut pending = Vec::new();
    let mut unavailable = false;
    let mut staging = Staging(None);
    for candidate in &request.candidates {
        // A deliverable that cannot be read (gone or refused) is reported unavailable.
        let Some((path, file)) = paths.first_readable(candidate, &seen) else {
            unavailable |= candidate.deliverable && !paths.already_seen(candidate, &seen);
            continue;
        };
        seen.insert(path.clone());
        if pending.len() >= MAX_FILES {
            continue;
        }
        let staged = if file.metadata().map_err(internal)?.len() > MAX_BYTES {
            Err(too_large())
        } else {
            stage(root, &mut staging, pending.len(), file)
        };
        let (staged, size, digest) = match staged {
            Err(GatewayApplicationError::Public { status: 413, .. }) => {
                unavailable |= candidate.deliverable;
                continue;
            }
            staged => staged?,
        };
        if size == 0 && !candidate.deliverable {
            continue;
        }
        let (name, mime) = named(candidate, &path);
        let kind = names::kind(&mime, &name.stored);
        let key = content_key(&name.units, &mime, size, &digest);
        if !keys.insert(key) {
            continue;
        }
        pending.push(PendingFile {
            origin_path: candidate.origin_path.clone(),
            staged,
            title: candidate.title.clone(),
            source_label: candidate.source_label.clone(),
            deliverable: candidate.deliverable,
            name,
            mime,
            kind,
            size,
            digest,
        });
    }

    Ok(ArtifactMaterializationResult {
        files: publish_files(root, clock, pending)?,
        unavailable,
    })
}

fn named(candidate: &ArtifactFileCandidate, path: &Path) -> (names::SafeName, String) {
    let fallback = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("attachment");
    let source_name = if candidate.name.is_empty() {
        fallback
    } else {
        &candidate.name
    };
    let name = names::safe_name(source_name);
    let path_string = path.to_string_lossy();
    let mime = names::normalized_mime(
        candidate
            .mime_type
            .as_deref()
            .unwrap_or_else(|| names::mime_for_path(&path_string)),
        &name.stored,
    );
    (name, mime)
}

fn stage(
    root: &Path,
    staging: &mut Staging,
    index: usize,
    mut file: File,
) -> Result<(PathBuf, u64, String), GatewayApplicationError> {
    let directory = match &staging.0 {
        Some(directory) => directory,
        None => {
            butler_platform::secure_fs::create_private_dir_all(root).map_err(internal)?;
            let directory = root.join(format!(".artifact-staging-{}", uuid::Uuid::new_v4()));
            butler_platform::secure_fs::create_private_dir(&directory).map_err(internal)?;
            staging.0.insert(directory)
        }
    };
    let path = directory.join(index.to_string());
    let mut digest = Sha256::new();
    let mut size = 0_u64;
    let mut chunk = vec![0_u8; 64 * 1024];
    butler_platform::secure_fs::replace_private(
        &path,
        |output| {
            loop {
                let n = file.read(&mut chunk).map_err(internal)?;
                if n == 0 {
                    break;
                }
                size += n as u64;
                if size > MAX_BYTES {
                    return Err(too_large());
                }
                digest.update(&chunk[..n]);
                output.write_all(&chunk[..n]).map_err(internal)?;
            }
            butler_platform::secure_fs::fault_checkpoint("message_materialize").map_err(internal)
        },
        internal,
    )?;
    Ok((path, size, format!("{:x}", digest.finalize())))
}

fn publish_files(
    root: &Path,
    clock: &dyn AppIdentityClock,
    pending: Vec<PendingFile>,
) -> Result<Vec<MaterializedResponderFile>, GatewayApplicationError> {
    let mut files = Vec::with_capacity(pending.len());
    for item in pending {
        let id = format!("file-{}", clock.new_uuid());
        if !valid_file_id(&id) {
            return Err(GatewayApplicationError::internal());
        }
        let created_at = clock.now_iso();
        butler_platform::secure_fs::fault_checkpoint("message_materialize_publish")
            .map_err(internal)?;
        butler_platform::secure_fs::rename(&item.staged, &root.join(&id)).map_err(internal)?;
        butler_platform::secure_fs::sync_directory(root)
            .unwrap_or(Ok(()))
            .map_err(internal)?;
        files.push(MaterializedResponderFile {
            origin_path: item.origin_path,
            id: id.clone(),
            title: item.title,
            source_label: item.source_label,
            deliverable: item.deliverable,
            kind: item.kind.into(),
            mime_type: item.mime,
            safe_name: item.name.stored,
            size_bytes: item.size,
            sha256: item.digest,
            storage_name: id,
            created_at,
        });
    }
    Ok(files)
}

fn content_key(name: &[u16], mime: &str, size: u64, digest: &str) -> Vec<u16> {
    let mut key = Vec::with_capacity(name.len() + mime.len() + digest.len() + 24);
    key.extend_from_slice(name);
    key.push(0);
    key.extend(mime.encode_utf16());
    key.push(0);
    key.extend(size.to_string().encode_utf16());
    key.push(0);
    key.extend(digest.encode_utf16());
    key
}

fn too_large() -> GatewayApplicationError {
    public(
        413,
        "message_file_too_large",
        "Attachment file is too large.",
    )
}

fn valid_file_id(id: &str) -> bool {
    id.len() == 41
        && id.starts_with("file-")
        && id[5..]
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() || byte == b'-')
}

fn internal(_: std::io::Error) -> GatewayApplicationError {
    GatewayApplicationError::internal()
}
fn public(status: u16, code: &str, message: &str) -> GatewayApplicationError {
    GatewayApplicationError::Public {
        status,
        code: code.into(),
        message: message.into(),
        source: None,
    }
}
