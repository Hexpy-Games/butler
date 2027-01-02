//! Windows: generic credentials in the user's Credential Manager (available
//! to the interactive user's processes, which is why the agent runs as a
//! logon task rather than a service).

use std::sync::Arc;

use super::{SecretBackend, SecretError};

pub(super) const CHECKS_SIGNATURE: bool = false;

pub(super) const BACKEND: SecretBackend = SecretBackend::CredentialManager;

pub(super) fn open() -> Result<Arc<keyring_core::CredentialStore>, SecretError> {
    let store: Arc<keyring_core::CredentialStore> =
        windows_native_keyring_store::Store::new().map_err(SecretError::Unavailable)?;
    Ok(store)
}

/// Windows has no Developer ID (Authenticode is not checked yet): the system
/// store is turned on by configuration only.
pub(super) fn developer_id_signed() -> bool {
    false
}

pub(super) fn quietly<T>(f: impl FnOnce() -> T) -> Option<T> {
    Some(f())
}
