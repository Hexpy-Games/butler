use super::{MIGRATION_MARKER, ProductVault, VaultError, VaultState};
use crate::vault::{KeychainSlot, cipher, device_key::DeviceKey, store::read_file};
use butler_platform::{
    secrets::{
        SecretStore, probe_sealed, quietly, system_store_can_judge_missing_key, unseal_secret,
    },
    secure_fs, sqlite,
};
use std::{
    fs, io,
    path::Path,
    sync::{MutexGuard, PoisonError, atomic::Ordering},
};

const ASIDE: &str = "auth/vault-aside";

impl ProductVault {
    pub fn sealed_for_another_key(&self, sealed: &[u8]) -> bool {
        self.vault
            .with_key(|key| Ok(cipher::sealed_for_another_key(key.identity(), sealed)))
            .unwrap_or(false)
    }

    pub fn has_finished_set_aside(&self) -> bool {
        fs::read_dir(self.data_root.join(ASIDE)).is_ok_and(|mut entries| {
            entries.any(|entry| {
                entry.is_ok_and(|entry| {
                    entry.file_name() != "pending"
                        && entry.file_type().is_ok_and(|kind| kind.is_dir())
                        && entry.path().join("vault-migration.json").is_file()
                })
            })
        })
    }

    pub fn key_missing(&self) -> bool {
        if self.asking.load(Ordering::Acquire)
            || !self.data_root.join(MIGRATION_MARKER).is_file()
            || !matches!(self.vault.state(), Ok(VaultState::Locked))
        {
            return false;
        }
        match self.unlock_kind() {
            Some("keychain") => quietly(|| {
                if !system_store_can_judge_missing_key() {
                    return Ok(false);
                }
                let store = SecretStore::system().map_err(VaultError::Store)?;
                self.judge_key(KeychainSlot::new(store, &self.data_root)?.read()?)
            })
            .is_some_and(|verdict| matches!(verdict, Ok(true))),
            Some("sealed") => self.sealed_key_missing().unwrap_or(false),
            _ => false,
        }
    }

    fn judge_key(&self, key: Option<DeviceKey>) -> Result<bool, VaultError> {
        let Some(key) = key else {
            let mut found = false;
            for path in [&self.vault.paths.file, &self.vault.paths.previous] {
                match fs::metadata(path) {
                    Ok(metadata) if metadata.is_file() => found = true,
                    Ok(_) => return Ok(false),
                    Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                    Err(error) => return Err(VaultError::Io(error)),
                }
            }
            return Ok(found);
        };
        let mut found = false;
        for path in [&self.vault.paths.file, &self.vault.paths.previous] {
            let sealed = match read_file(path, VaultError::Absent) {
                Ok(sealed) => sealed,
                Err(VaultError::Absent) => continue,
                Err(error) => return Err(error),
            };
            if !matches!(
                cipher::open_with(key.identity(), &sealed),
                Err(VaultError::Refused)
            ) || !cipher::sealed_for_another_key(key.identity(), &sealed)
            {
                return Ok(false);
            }
            found = true;
        }
        Ok(found)
    }

    fn sealed_key_missing(&self) -> Result<bool, VaultError> {
        let path = self.data_root.join("auth/vault-key.cred");
        let key = crate::vault::keychain_key(&self.data_root)?;
        let read = || -> Result<_, VaultError> {
            let bytes = match fs::read(&path) {
                Ok(bytes) => bytes,
                Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
                Err(error) => return Err(VaultError::Io(error)),
            };
            match unseal_secret(key.service(), &bytes) {
                Ok(value) => DeviceKey::parse(value.expose()).map(Some),
                Err(error) if error.kind() == io::ErrorKind::InvalidData => Ok(None),
                Err(error) => Err(VaultError::Io(error)),
            }
        };
        if let Some(key) = read()?
            && !self.judge_key(Some(key))?
        {
            return Ok(false);
        }
        if !probe_sealed() {
            return Ok(false);
        }
        self.judge_key(read()?)
    }

    pub fn set_aside(&self) -> Result<(), VaultError> {
        let _unlocking = self
            .unlocking
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let _change = self.vault.change_lock()?;
        if !self.key_missing() {
            return Err(VaultError::Locked);
        }
        let aside = self.data_root.join(ASIDE);
        let pending = aside.join("pending");
        let auth = self.data_root.join("auth");
        secure_fs::create_private_dir_all(&aside).map_err(VaultError::Io)?;
        secure_fs::create_private_dir(&pending).map_err(VaultError::Io)?;
        sync(&aside)?;
        move_into(&auth, &pending, "vault-migration.json")?;
        sync(&auth)?;
        sync(&pending)?;
        self.finish_move(&auth, &aside, &pending)
    }

    /// Keeps opening and creation serialized until the caller finishes enabling.
    pub fn finish_set_aside(&self) -> Result<MutexGuard<'_, ()>, VaultError> {
        let unlocking = self
            .unlocking
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let aside = self.data_root.join(ASIDE);
        let pending = aside.join("pending");
        if !pending.try_exists().map_err(VaultError::Io)? {
            return Ok(unlocking);
        }
        let _change = self.vault.change_lock()?;
        if pending.try_exists().map_err(VaultError::Io)? {
            let auth = self.data_root.join("auth");
            if pending
                .join("vault-migration.json")
                .try_exists()
                .map_err(VaultError::Io)?
            {
                move_into(&auth, &pending, "vault-migration.json")?;
                sync(&auth)?;
                sync(&pending)?;
                self.finish_move(&auth, &aside, &pending)?;
            } else {
                fs::remove_dir(&pending).map_err(VaultError::Io)?;
                sync(&aside)?;
            }
        }
        Ok(unlocking)
    }

    fn finish_move(&self, auth: &Path, aside: &Path, pending: &Path) -> Result<(), VaultError> {
        for name in ["vault.age", "vault.age.prev", "vault-key.cred"] {
            move_into(auth, pending, name)?;
        }
        sync(auth)?;
        sync(pending)?;
        let name: String = sqlite::Connection::open_in_memory()
            .and_then(|db| {
                db.query_row("SELECT strftime('%Y%m%dT%H%M%SZ', 'now')", [], |row| {
                    row.get(0)
                })
            })
            .map_err(|error| VaultError::Io(io::Error::other(error)))?;
        rename_new(pending, &aside.join(name))?;
        self.vault.lock();
        *self
            .unlock_failed
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = None;
        if sync(aside).is_err() {
            eprintln!("[vault] set-aside directory sync failed");
        }
        Ok(())
    }
}

fn move_into(from: &Path, to: &Path, name: &str) -> Result<(), VaultError> {
    let source = from.join(name);
    match fs::symlink_metadata(&source) {
        Ok(_) => rename_new(&source, &to.join(name)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(VaultError::Io(error)),
    }
}

fn rename_new(from: &Path, to: &Path) -> Result<(), VaultError> {
    match fs::symlink_metadata(to) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            secure_fs::rename(from, to).map_err(VaultError::Io)
        }
        Err(error) => Err(VaultError::Io(error)),
        Ok(_) => Err(VaultError::AlreadyExists),
    }
}

fn sync(path: &Path) -> Result<(), VaultError> {
    secure_fs::sync_directory(path)
        .unwrap_or(Ok(()))
        .map_err(VaultError::Io)
}
