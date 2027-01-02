use std::{
    error::Error,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::Arc,
};

use crate::cognition::sealed::set_aside_refused;
use butler_platform::secure_fs;
use butler_vault::vault::{self, ProductVault, VaultError};
use serde::{Serialize, de::DeserializeOwned};

use crate::cognition::{
    CognitionCode, CognitionError, CognitionPathEnvironment, CognitionResult, ensure_data_authority,
};

/// The encoding for new feedback files.
#[derive(Clone)]
pub enum Sealing {
    /// UTF-8 JSON without a configured vault.
    Plain,
    /// JSON sealed by the product vault.
    Vault(Arc<ProductVault>),
}

/// A feedback store bound to its mutable data root.
#[derive(Clone)]
pub struct FeedbackStore {
    data_root: PathBuf,
    root: PathBuf,
    sealing: Sealing,
}

impl FeedbackStore {
    /// None when a vault is in use but locked or its key store is unavailable.
    pub fn open(
        data_root: &Path,
        paths: &CognitionPathEnvironment,
    ) -> CognitionResult<Option<Self>> {
        let root = paths.feedback_root(data_root);
        ensure_data_authority(data_root, &[&root])?;
        let vault = vault::shared(data_root);
        let sealing = match vault.active() {
            Ok(false) => Sealing::Plain,
            Ok(true) => Sealing::Vault(vault),
            Err(_) => return Ok(None),
        };
        Ok(Some(Self {
            data_root: data_root.to_owned(),
            root,
            sealing,
        }))
    }

    /// Reads a JSON file, if present.
    pub fn read_json<T: DeserializeOwned>(&self, rel: &str) -> CognitionResult<Option<T>> {
        self.read_bytes(rel)?
            .map(|bytes| serde_json::from_slice(&bytes).map_err(failed))
            .transpose()
    }

    /// Atomically replaces a JSON file.
    pub fn write_json<T: Serialize>(&self, rel: &str, value: &T) -> CognitionResult<()> {
        let mut bytes = serde_json::to_vec(value).map_err(failed)?;
        bytes.push(b'\n');
        self.write_bytes(rel, bytes)
    }

    /// Reads records from a JSONL file, if present.
    pub fn read_lines<T: DeserializeOwned>(&self, rel: &str) -> CognitionResult<Vec<T>> {
        let Some(bytes) = self.read_bytes(rel)? else {
            return Ok(Vec::new());
        };
        bytes
            .split(|byte| *byte == b'\n')
            .filter(|line| !line.iter().all(u8::is_ascii_whitespace))
            .map(|line| serde_json::from_slice(line).map_err(failed))
            .collect()
    }

    /// Atomically replaces a JSONL file.
    pub fn write_lines<T: Serialize>(&self, rel: &str, lines: &[T]) -> CognitionResult<()> {
        let mut bytes = Vec::new();
        for line in lines {
            bytes.extend(serde_json::to_vec(line).map_err(failed)?);
            bytes.push(b'\n');
        }
        self.write_bytes(rel, bytes)
    }

    /// Lists a feedback directory’s entry names in sorted order.
    pub fn list(&self, rel_dir: &str) -> CognitionResult<Vec<String>> {
        let path = self.root.join(rel_dir);
        ensure_data_authority(&self.data_root, &[&path])?;
        let entries = match fs::read_dir(path) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(failed(error)),
        };
        let mut names = Vec::new();
        for entry in entries {
            names.extend(entry.map_err(failed)?.file_name().into_string().ok());
        }
        names.sort_unstable();
        Ok(names)
    }

    /// Removes a feedback file, if present.
    pub fn remove(&self, rel: &str) -> CognitionResult<()> {
        let path = self.root.join(rel);
        ensure_data_authority(&self.data_root, &[&path])?;
        match fs::remove_file(path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            result => result.map_err(failed),
        }
    }

    fn read_bytes(&self, rel: &str) -> CognitionResult<Option<Vec<u8>>> {
        let path = self.root.join(rel);
        ensure_data_authority(&self.data_root, &[&path])?;
        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(failed(error)),
        };
        if !ProductVault::is_sealed_blob(&bytes) {
            return Ok(Some(bytes));
        }
        match &self.sealing {
            Sealing::Vault(vault) => match vault.open_blob(&bytes) {
                Ok(plain) => Ok(Some(plain)),
                Err(VaultError::Refused)
                    if set_aside_refused(
                        &self.data_root,
                        &self.root,
                        &path,
                        vault,
                        &bytes,
                        "feedback",
                    )
                    .map_err(locked)? =>
                {
                    Ok(None)
                }
                Err(error) => Err(locked(error)),
            },
            Sealing::Plain => Err(locked(io::Error::other("Feedback file is sealed"))),
        }
    }

    fn write_bytes(&self, rel: &str, plain: Vec<u8>) -> CognitionResult<()> {
        let path = self.root.join(rel);
        let parent = path
            .parent()
            .ok_or_else(|| failed(io::Error::other("Feedback path has no parent")))?;
        ensure_data_authority(&self.data_root, &[parent, &path])?;
        secure_fs::create_private_dir_all(parent).map_err(failed)?;
        let _ = self.read_bytes(rel)?;
        let bytes = match &self.sealing {
            Sealing::Vault(vault) => vault.seal_blob(&plain).map_err(locked)?,
            Sealing::Plain => plain,
        };
        secure_fs::replace_private(&path, |file| file.write_all(&bytes).map_err(failed), failed)
    }
}

/// The general scope or a project id safe to use as a path component.
pub fn scope_key(project: Option<&str>) -> Option<String> {
    let id = project.unwrap_or("general");
    let mut bytes = id.bytes();
    (id.len() <= 128
        && bytes
            .next()
            .is_some_and(|first| first.is_ascii_alphanumeric())
        && bytes.all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-')))
    .then(|| id.to_owned())
}

pub(super) fn failed(error: impl Error + Send + Sync + 'static) -> CognitionError {
    CognitionError::new(CognitionCode::MemoryFeedbackFailed, error.to_string()).with_source(error)
}

fn locked(error: impl Error + Send + Sync + 'static) -> CognitionError {
    CognitionError::new(CognitionCode::MemoryFeedbackLocked, error.to_string()).with_source(error)
}
