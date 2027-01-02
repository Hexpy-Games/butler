use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
};

use butler_platform::secure_fs;
use butler_vault::vault::{self, ProductVault, VaultError};

pub(super) const SET_ASIDE: &str = "vault-aside";

/// What a private text file holds for this process.
pub enum SealedText {
    /// The file does not exist.
    Missing,
    /// The UTF-8 text read from a plain or sealed file.
    Text(String),
    /// The sealed file could not be opened with the product vault.
    Locked,
}

/// Reads a private text file that may be plain or sealed with the product vault.
pub fn read_sealed_text(
    data_root: &Path,
    memory_root: &Path,
    path: &Path,
) -> io::Result<SealedText> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(SealedText::Missing),
        Err(error) => return Err(error),
    };
    let bytes = if ProductVault::is_sealed_blob(&bytes) {
        let vault = vault::shared(data_root);
        if !matches!(vault.active(), Ok(true)) {
            return Ok(SealedText::Locked);
        }
        match vault.open_blob(&bytes) {
            Ok(plain) => plain,
            Err(VaultError::Refused) => {
                return Ok(
                    if set_aside_refused(
                        data_root,
                        memory_root,
                        path,
                        &vault,
                        &bytes,
                        "memory page",
                    )? {
                        SealedText::Missing
                    } else {
                        SealedText::Locked
                    },
                );
            }
            Err(_) => return Ok(SealedText::Locked),
        }
    } else {
        bytes
    };
    String::from_utf8(bytes)
        .map(SealedText::Text)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error.utf8_error()))
}

/// Replaces a private text file, sealed when the vault is active.
/// False when nothing was written because the vault is locked.
pub fn write_sealed_text(data_root: &Path, path: &Path, text: &str) -> io::Result<bool> {
    let vault = vault::shared(data_root);
    match vault.active() {
        Ok(true) => {
            match fs::read(path) {
                Ok(bytes) if ProductVault::is_sealed_blob(&bytes) => {
                    if vault.open_blob(&bytes).is_err() {
                        return Ok(false);
                    }
                }
                Ok(_) => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error),
            }
            let sealed = vault.seal_blob(text.as_bytes()).map_err(io::Error::other)?;
            secure_fs::replace_private(path, |file| file.write_all(&sealed), |error| error)?;
        }
        Ok(false) => {
            match fs::read(path) {
                Ok(bytes) if ProductVault::is_sealed_blob(&bytes) => {
                    return Err(io::Error::other("sealed page without a vault"));
                }
                Ok(_) => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error),
            }
            secure_fs::replace_private(
                path,
                |file| file.write_all(text.as_bytes()),
                |error| error,
            )?;
        }
        Err(_) => return Ok(false),
    }
    Ok(true)
}

/// True when the product vault exists but cannot be used right now.
pub fn vault_locked(data_root: &Path) -> bool {
    vault::shared(data_root).active().is_err()
}

/// True when the product vault is active.
pub fn vault_active(data_root: &Path) -> bool {
    matches!(vault::shared(data_root).active(), Ok(true))
}

/// Seals shown pages that are still plain text, content unchanged.
pub fn reseal_plain(data_root: &Path, paths: &[PathBuf]) -> io::Result<usize> {
    let mut count = 0;
    for path in paths {
        let bytes = match fs::read(path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error),
        };
        if ProductVault::is_sealed_blob(&bytes) {
            continue;
        }
        let text = std::str::from_utf8(&bytes)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        if write_sealed_text(data_root, path, text)? {
            count += 1;
        }
    }
    Ok(count)
}

pub(super) fn set_aside_refused(
    data_root: &Path,
    root: &Path,
    path: &Path,
    vault: &ProductVault,
    bytes: &[u8],
    kind: &str,
) -> io::Result<bool> {
    if !vault.sealed_for_another_key(bytes) {
        butler_core::diagnostic!("[memory] {kind} sealed file is damaged");
        return Ok(false);
    }
    if !vault.has_finished_set_aside() {
        return Ok(false);
    }
    static MOVING: Mutex<()> = Mutex::new(());
    let _moving = MOVING.lock().unwrap_or_else(PoisonError::into_inner);
    match fs::read(path) {
        Ok(current) if current != bytes => return Ok(false),
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(true),
        Err(error) => return Err(error),
    }
    let aside = root.join(SET_ASIDE);
    let target = aside.join(uuid::Uuid::new_v4().to_string());
    super::ensure_data_authority(data_root, &[&aside, &target]).map_err(io::Error::other)?;
    secure_fs::create_private_dir_all(&aside)?;
    match fs::symlink_metadata(&target) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
        Ok(_) => return Err(io::ErrorKind::AlreadyExists.into()),
    }
    match secure_fs::rename(path, &target) {
        Ok(()) => butler_core::diagnostic!("[memory] moved {kind} sealed for another key"),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    Ok(true)
}
