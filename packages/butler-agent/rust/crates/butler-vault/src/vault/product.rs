//! The product's vault after a verified copy from its legacy stores.
use super::{ItemKind, KeychainSlot, NewItem, Vault, VaultError, VaultPaths, VaultState};
use butler_platform::secrets::{SecretKey, SecretStore, SecretText, quietly};
use butler_platform::secure_fs;
use std::collections::HashMap;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

mod renew;

pub const DECLINED_MARKER: &str = "auth/vault-declined.json";

pub const MIGRATION_MARKER: &str = "auth/vault-migration.json";

/// Where a legacy secret may be: a system-store entry, or a value already read.
pub enum LegacySource {
    System(SecretKey),
    Value(SecretText),
}

/// One secret to copy: its vault id and kind, and its legacy places in order
/// (the first that holds a value wins).
pub struct LegacyItem {
    pub id: String,
    pub kind: ItemKind,
    pub sources: Vec<LegacySource>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SwitchReport {
    pub already: bool,
    pub copied: usize,
    pub missing: usize,
}

pub struct ProductVault {
    data_root: PathBuf,
    vault: Vault,
    unlocking: Mutex<()>,
    unlock_failed: Mutex<Option<Instant>>,
    asking: AtomicBool,
}

/// The process's one ProductVault for `data_root` (key: secure_fs::canonicalize,
/// else the path as given). No other I/O.
pub fn shared(data_root: &Path) -> Arc<ProductVault> {
    static VAULTS: OnceLock<Mutex<HashMap<PathBuf, Arc<ProductVault>>>> = OnceLock::new();
    let root = secure_fs::canonicalize(data_root).unwrap_or_else(|_| data_root.to_path_buf());
    let mut vaults = VAULTS
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    vaults
        .entry(root.clone())
        .or_insert_with(|| {
            Arc::new(ProductVault {
                vault: Vault::new(VaultPaths::in_data_root(&root)),
                data_root: root,
                unlocking: Mutex::new(()),
                unlock_failed: Mutex::new(None),
                asking: AtomicBool::new(false),
            })
        })
        .clone()
}

impl ProductVault {
    /// Whether this data folder's secrets live in the vault. A locked vault
    /// retries opening without interaction at most once every ten seconds.
    pub fn active(&self) -> Result<bool, VaultError> {
        if !self.data_root.join(MIGRATION_MARKER).is_file() {
            return Ok(false);
        }
        if self.vault.state()? == VaultState::Unlocked {
            return Ok(true);
        }
        if self.defer_unlock() || self.unlock_kind() == Some("password") {
            return Err(VaultError::Locked);
        }
        let _unlocking = self
            .unlocking
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        match self.vault.state()? {
            VaultState::Unlocked => return Ok(true),
            VaultState::Absent => return Err(VaultError::Absent),
            VaultState::Locked => (),
        }
        if self.defer_unlock() {
            return Err(VaultError::Locked);
        }
        let result = match self.unlock_kind() {
            Some("password") => return Err(VaultError::Locked),
            Some("sealed") => KeychainSlot::sealed(&self.data_root)
                .and_then(|slot| self.vault.unlock_with_keychain(&slot)),
            _ => quietly(|| self.unlock_keychain()).unwrap_or(Err(VaultError::Locked)),
        };
        if result.is_err() {
            *self
                .unlock_failed
                .lock()
                .unwrap_or_else(PoisonError::into_inner) = Some(Instant::now());
        }
        result.map(|()| true)
    }

    fn defer_unlock(&self) -> bool {
        self.asking.load(Ordering::Acquire)
            || self
                .unlock_failed
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .is_some_and(|failed| failed.elapsed() < Duration::from_secs(10))
    }

    fn unlock_keychain(&self) -> Result<(), VaultError> {
        let store = SecretStore::system().map_err(VaultError::Store)?;
        let slot = KeychainSlot::new(store, &self.data_root)?;
        self.vault.unlock_with_keychain(&slot)
    }

    /// Gives the system keychain one chance per process to ask for access.
    pub fn start_asking(self: &Arc<Self>, on_error: impl FnOnce(VaultError) + Send + 'static) {
        static ASKED: AtomicBool = AtomicBool::new(false);

        if self.unlock_kind() != Some("keychain")
            || !matches!(self.vault.state(), Ok(VaultState::Locked))
            || ASKED.swap(true, Ordering::Relaxed)
        {
            return;
        }

        struct Asking(Arc<ProductVault>);
        impl Drop for Asking {
            fn drop(&mut self) {
                self.0.asking.store(false, Ordering::Release);
            }
        }
        self.asking.store(true, Ordering::Release);
        let asking = Asking(self.clone());
        std::thread::spawn(move || {
            match asking.0.unlock_keychain() {
                Ok(()) => {
                    *asking
                        .0
                        .unlock_failed
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner) = None;
                }
                Err(error) => on_error(error),
            }
            drop(asking);
        });
    }

    /// Reads every legacy secret before opening the vault, then writes them,
    /// reads each back and writes the marker. Any error
    /// leaves the marker absent, so the legacy stores keep serving and the
    /// next start copies again.
    pub fn switch(
        &self,
        slot: &KeychainSlot,
        unlock: &'static str,
        store: Option<&SecretStore>,
        strict: bool,
        items: impl FnOnce() -> io::Result<Vec<LegacyItem>>,
    ) -> Result<SwitchReport, VaultError> {
        self.copy_legacy(unlock, store, strict, items, || {
            match self.vault.state()? {
                VaultState::Absent => self.vault.create_with_keychain(slot),
                VaultState::Locked => self.vault.unlock_with_keychain(slot),
                VaultState::Unlocked => Ok(()),
            }
        })
    }

    pub fn switch_with_password(
        &self,
        password: &SecretText,
        store: Option<&SecretStore>,
        items: impl FnOnce() -> io::Result<Vec<LegacyItem>>,
    ) -> Result<SwitchReport, VaultError> {
        self.copy_legacy("password", store, false, items, || {
            match self.vault.state()? {
                VaultState::Absent => self.vault.create_with_password(password),
                VaultState::Locked | VaultState::Unlocked => Err(VaultError::AlreadyExists),
            }
        })
    }

    fn copy_legacy(
        &self,
        unlock: &'static str,
        store: Option<&SecretStore>,
        strict: bool,
        items: impl FnOnce() -> io::Result<Vec<LegacyItem>>,
        open: impl FnOnce() -> Result<(), VaultError>,
    ) -> Result<SwitchReport, VaultError> {
        if self.data_root.join(MIGRATION_MARKER).is_file() {
            return Ok(SwitchReport {
                already: true,
                ..SwitchReport::default()
            });
        }
        let mut found = Vec::new();
        let mut kept = Vec::new();
        let mut missing = 0;
        for item in items().map_err(VaultError::Io)? {
            let missing_store = strict
                && store.is_none()
                && item
                    .sources
                    .iter()
                    .any(|source| matches!(source, LegacySource::System(_)));
            let mut value = None;
            for source in item.sources {
                value = match source {
                    LegacySource::System(key) => store
                        .map(|store| store.get(&key))
                        .transpose()
                        .map_err(VaultError::Store)?
                        .flatten(),
                    LegacySource::Value(value) => Some(value),
                };
                if value.is_some() {
                    break;
                }
            }
            if let Some(value) = value {
                kept.push((item.id.clone(), SecretText::new(value.expose().to_owned())));
                found.push(NewItem {
                    id: item.id,
                    kind: item.kind,
                    value,
                });
            } else if missing_store {
                return Err(VaultError::NotSystemStore);
            } else {
                missing += 1;
            }
        }
        open()?;
        let copied = found.len();
        if !found.is_empty() {
            self.vault.put_many(found)?;
        }
        let payload = self.vault.read()?;
        for (id, value) in kept {
            if payload
                .item(&id)
                .is_none_or(|item| item.value.expose() != value.expose())
            {
                return Err(VaultError::CopyMismatch);
            }
        }
        self.write_marker(unlock, copied)?;
        Ok(SwitchReport {
            already: false,
            copied,
            missing,
        })
    }

    pub fn set_recovery_recipient(
        &self,
        old: Option<&str>,
        new: Option<&str>,
    ) -> Result<(), VaultError> {
        self.vault.set_recovery_recipient(old, new)
    }

    pub fn write_marker(&self, unlock: &'static str, copied: usize) -> Result<(), VaultError> {
        let migrated_at = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_millis());
        let marker = serde_json::json!({"format": 1, "unlock": unlock, "items": copied, "migrated_at": migrated_at});
        secure_fs::replace_private(
            &self.data_root.join(MIGRATION_MARKER),
            |file| file.write_all(marker.to_string().as_bytes()),
            std::convert::identity,
        )
        .map_err(VaultError::Io)
    }

    pub fn unlock_kind(&self) -> Option<&'static str> {
        let bytes = std::fs::read(self.data_root.join(MIGRATION_MARKER)).ok()?;
        let marker: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
        match marker.get("unlock").and_then(serde_json::Value::as_str) {
            None | Some("keychain") => Some("keychain"),
            Some("sealed") => Some("sealed"),
            Some("password") => Some("password"),
            _ => None,
        }
    }

    pub fn unattended(&self) -> bool {
        matches!(self.unlock_kind(), Some("keychain" | "sealed"))
    }

    pub fn unlock_with_password(&self, password: &SecretText) -> Result<(), VaultError> {
        self.vault.unlock_with_password(password)?;
        *self
            .unlock_failed
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = None;
        Ok(())
    }

    pub fn change_password(
        &self,
        current: &SecretText,
        new: &SecretText,
    ) -> Result<(), VaultError> {
        if self.unlock_kind() != Some("password") {
            return Err(VaultError::LastUnlockPath);
        }
        self.vault.unlock_with_password(current)?;
        self.vault.set_password(new)
    }

    pub fn has_password(&self) -> bool {
        self.vault.has_password().unwrap_or(false)
    }

    pub fn items_with_prefix(&self, prefix: &str) -> Result<Vec<(String, SecretText)>, VaultError> {
        Ok(self
            .vault
            .read()?
            .items
            .iter()
            .filter(|item| item.id.starts_with(prefix))
            .map(|item| (item.id.clone(), item.value.to_secret_text()))
            .collect())
    }

    pub fn item_kinds(&self) -> Result<Vec<ItemKind>, VaultError> {
        Ok(self
            .vault
            .read()?
            .items
            .iter()
            .map(|item| item.kind)
            .collect())
    }

    pub fn decline(&self) -> Result<(), VaultError> {
        secure_fs::create_private_dir_all(&self.data_root.join("auth")).map_err(VaultError::Io)?;
        let declined_at = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_millis());
        let marker = serde_json::json!({"declined_at": declined_at});
        secure_fs::replace_private(
            &self.data_root.join(DECLINED_MARKER),
            |file| file.write_all(marker.to_string().as_bytes()),
            std::convert::identity,
        )
        .map_err(VaultError::Io)
    }

    pub fn declined(&self) -> bool {
        self.data_root.join(DECLINED_MARKER).is_file()
    }

    pub fn seal_blob(&self, plain: &[u8]) -> Result<Vec<u8>, VaultError> {
        self.vault.seal_blob(plain)
    }

    pub fn open_blob(&self, sealed: &[u8]) -> Result<Vec<u8>, VaultError> {
        self.vault.open_blob(sealed)
    }

    pub fn get(&self, id: &str) -> Result<Option<SecretText>, VaultError> {
        self.vault.get(id)
    }

    pub fn put(&self, id: &str, kind: ItemKind, value: SecretText) -> Result<(), VaultError> {
        self.vault.put(NewItem {
            id: id.into(),
            kind,
            value,
        })
    }

    pub fn delete(&self, id: &str) -> Result<bool, VaultError> {
        self.vault.delete(id)
    }
}
