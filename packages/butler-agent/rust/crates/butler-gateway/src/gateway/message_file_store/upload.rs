//! File bytes for App message uploads; AppApplication retains row and owner authority.

use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
};

use bytes::Bytes;
use sha2::{Digest, Sha256};

use super::{classify, names};
use crate::gateway::{
    AppFileWrite, AppIdentityClock, AppMessageFileSnapshot, GatewayApplicationError,
    MaterializedResponderFile,
};
use butler_runtime::context::{PdfTextError, extract_pdf_text, pdf_sidecar_text};

const MAX_BYTES: usize = 10 * 1024 * 1024;

pub(super) fn write(
    root: &Path,
    clock: &dyn AppIdentityClock,
    input: AppFileWrite,
) -> Result<MaterializedResponderFile, GatewayApplicationError> {
    let AppFileWrite {
        name,
        mime_type,
        bytes,
    } = input;
    if bytes.is_empty() {
        return Err(public(
            400,
            "message_file_empty",
            "Attachment file is empty.",
        ));
    }
    if bytes.len() > MAX_BYTES {
        return Err(public(
            413,
            "message_file_too_large",
            "Attachment file is too large.",
        ));
    }
    let safe_name = names::safe_name(&name).stored;
    let (kind, mime_type) = classify::classify(mime_type.as_deref(), &safe_name, &bytes);
    let id = format!("file-{}", clock.new_uuid());
    if !valid_id(&id) {
        return Err(GatewayApplicationError::internal());
    }
    let file = MaterializedResponderFile {
        origin_path: None,
        title: None,
        source_label: None,
        deliverable: false,
        id: id.clone(),
        kind: kind.into(),
        mime_type,
        safe_name,
        size_bytes: bytes.len() as u64,
        sha256: format!("{:x}", Sha256::digest(&bytes)),
        storage_name: id.clone(),
        created_at: clock.now_iso(),
    };
    fs::create_dir_all(root).map_err(internal)?;
    replace_private(root.join(id), &bytes, "message_upload").map_err(internal)?;
    drop(bytes);
    Ok(file)
}

pub(super) fn prepare(
    root: &Path,
    file: &AppMessageFileSnapshot,
) -> Result<(), GatewayApplicationError> {
    if !is_pdf(file) {
        return Ok(());
    }
    let path = file_path(root, file)?;
    let text = {
        let extraction = match fs::read(&path) {
            Ok(bytes) => extract_pdf_text(&bytes),
            Err(error) => Err(PdfTextError::Extraction(error.into())),
        };
        pdf_sidecar_text(extraction)
    };
    let mut sidecar = path.as_os_str().to_os_string();
    sidecar.push(".txt");
    replace_private(PathBuf::from(sidecar), text.as_bytes(), "pdf_sidecar").map_err(internal)
}

pub(super) fn open(
    root: &Path,
    file: &AppMessageFileSnapshot,
) -> Result<(std::fs::File, u64), GatewayApplicationError> {
    let path = file_path(root, file)?;
    // A download can retain its row snapshot while cleanup unlinks the original.
    let file = butler_platform::secure_fs::open_read_no_follow(&path).map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            public(404, "message_file_not_found", "Attachment file not found.")
        } else {
            internal(error)
        }
    })?;
    let metadata = file.metadata().map_err(internal)?;
    if !metadata.is_file() {
        return Err(GatewayApplicationError::internal());
    }
    Ok((file, metadata.len()))
}

fn file_path(
    root: &Path,
    file: &AppMessageFileSnapshot,
) -> Result<PathBuf, GatewayApplicationError> {
    if file.storage_name != file.id || !valid_id(&file.id) {
        return Err(public(
            404,
            "message_file_not_found",
            "Attachment file not found.",
        ));
    }
    Ok(root.join(&file.id))
}

fn valid_id(id: &str) -> bool {
    id.get(..5)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("file-"))
        && id.len() == 41
        && id[5..]
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() || byte == b'-')
}

fn is_pdf(file: &AppMessageFileSnapshot) -> bool {
    file.mime_type == "application/pdf"
}

fn public(status: u16, code: &str, message: &str) -> GatewayApplicationError {
    GatewayApplicationError::Public {
        status,
        code: code.into(),
        message: message.into(),
        source: None,
    }
}

fn internal(_: std::io::Error) -> GatewayApplicationError {
    GatewayApplicationError::internal()
}

fn replace_private(path: impl AsRef<Path>, bytes: &[u8], point: &str) -> std::io::Result<()> {
    butler_platform::secure_fs::replace_private(
        path.as_ref(),
        |file| butler_platform::secure_fs::fault_write(file, bytes, point),
        |error| error,
    )
}

pub(super) fn replace_still(
    root: &Path,
    file: AppMessageFileSnapshot,
    bytes: &Bytes,
    name: String,
) -> Result<MaterializedResponderFile, GatewayApplicationError> {
    if !file.safe_name.starts_with("browser-step-")
        || file.mime_type != "image/jpeg"
        || bytes.len() > 24 * 1024
    {
        return Err(GatewayApplicationError::internal());
    }
    let path = file_path(root, &file)?;
    replace_private(path, bytes, "browser_still").map_err(internal)?;
    Ok(MaterializedResponderFile {
        origin_path: None,
        title: None,
        source_label: None,
        deliverable: false,
        id: file.id,
        kind: file.kind,
        mime_type: file.mime_type,
        safe_name: name,
        size_bytes: bytes.len() as u64,
        sha256: format!("{:x}", Sha256::digest(bytes)),
        storage_name: file.storage_name,
        created_at: file.created_at,
    })
}

/// Metadata has already been conditionally deleted by the App writer lane.
pub(super) fn remove(root: &Path, ids: &[String]) -> Result<(), GatewayApplicationError> {
    if !ids.iter().all(|id| valid_id(id)) {
        return Err(GatewayApplicationError::internal());
    }
    for id in ids {
        for suffix in ["", ".txt"] {
            remove_if_present(&root.join(format!("{id}{suffix}")))?;
        }
    }
    remove_derivatives(root, ids)
}

/// Image derivatives are named `<file id>.visual.<digest>`; one listing of the
/// folder finds those of every id.
fn remove_derivatives(root: &Path, ids: &[String]) -> Result<(), GatewayApplicationError> {
    let entries = match fs::read_dir(root) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(internal(error)),
    };
    let ids: HashSet<&str> = ids.iter().map(String::as_str).collect();
    for entry in entries {
        let entry = entry.map_err(internal)?;
        let name = entry.file_name();
        let owner = name.to_str().and_then(|name| name.split_once(".visual."));
        if owner.is_some_and(|(id, _)| ids.contains(id)) {
            remove_if_present(&entry.path())?;
        }
    }
    Ok(())
}

fn remove_if_present(path: &Path) -> Result<(), GatewayApplicationError> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(internal(error)),
        _ => Ok(()),
    }
}
