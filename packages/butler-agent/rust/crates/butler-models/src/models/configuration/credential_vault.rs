//! The primitives every key change is built from (#217): writing a key to
//! the store the policy picks and its masked record to the credentials file,
//! reading a key when a request needs it, and carrying out the journaled
//! removals of store entries nothing uses any more.

use std::path::Path;

use butler_platform::secrets::{SYSTEM_BACKEND, SecretBackend, SecretText};
use butler_vault::vault::ItemKind;

use super::ModelConfiguration;
use super::credential_admin::{CredentialDraft, CredentialError};
use super::credentials::{
    self, CREDENTIALS_FILE, CredentialRecord, CredentialsFile, PendingRemoval, SecretHome,
};
use super::secret_store::CredentialStoreError;
use super::{sealed, secret_store};
use crate::models::{CredentialView, ModelCatalogError};

impl ModelConfiguration {
    pub(super) async fn store_custom_endpoint_key(
        &self,
        provider: &str,
        label: &str,
        key: Option<&str>,
    ) -> Result<Option<String>, CredentialError> {
        let Some(key) = key.filter(|key| !key.trim().is_empty()) else {
            return Ok(None);
        };
        let (_lock, mut file) = self.open_credentials(&self.data_root).await?;
        let draft = CredentialDraft {
            id: format!("cred_{}", uuid::Uuid::new_v4()),
            provider_id: provider.into(),
            label: label.into(),
            created_at: self.clock.now_iso(),
        };
        self.write_credential(&self.data_root, &mut file, draft, key, None)
            .await
            .map(|view| Some(view.id))
    }

    pub(super) async fn remove_custom_endpoint_key(
        &self,
        file: &mut CredentialsFile,
        provider: &str,
        id: String,
    ) -> Result<(), CredentialError> {
        let known = self.registration_catalog();
        let records = file.records(&known, self.clock.as_ref());
        if let Some(record) = records
            .iter()
            .find(|record| record.id == id && record.provider_id == provider)
        {
            file.remove(&id);
            if let SecretHome::Store(backend) = record.home {
                file.schedule_removal(&PendingRemoval {
                    backend,
                    provider_id: record.provider_id.clone(),
                    id,
                });
            }
            file.save(&self.data_root.join(CREDENTIALS_FILE))?;
            self.flush_removals(&self.data_root, file).await;
        }
        Ok(())
    }

    /// Stores `secret` for `draft` where the policy puts new keys, then
    /// writes the record (masked, fingerprinted) to `file`. A key moved from
    /// another store is journaled for removal there. The caller holds the
    /// configuration write lock and the file's change lock.
    pub(super) async fn write_credential(
        &self,
        root: &Path,
        file: &mut CredentialsFile,
        draft: CredentialDraft,
        secret: &str,
        previous: Option<&SecretHome>,
    ) -> Result<CredentialView, CredentialError> {
        if sealed::is_enabled() {
            return self
                .write_sealed_credential(root, file, draft, secret)
                .await;
        }
        butler_log::register_secret_for(
            &format!("credential:{}:{}", draft.provider_id, draft.id),
            secret,
        );
        let vault = self.secrets.vault(root).await?;
        let target = if vault.is_none() {
            Some(self.secrets.target(root).await?)
        } else {
            None
        };
        let backend = target
            .as_ref()
            .map_or(SYSTEM_BACKEND, |target| target.store.backend());
        let key = secret_store::key(root, backend, &draft.provider_id, &draft.id)
            .map_err(|error| CredentialError::Store(error.into()))?;
        let vault_id = secret_store::vault_id(&draft.provider_id, &draft.id);
        if let Some(vault) = vault.clone() {
            let id = vault_id.clone();
            let value = SecretText::new(secret.to_owned());
            self.secrets
                .vault_call(move || vault.put(&id, ItemKind::ApiKey, value))
                .await?;
        } else if let Some(target) = &target {
            self.secrets.put(&target.store, &key, secret).await?;
        }
        let record = CredentialRecord {
            fingerprint: secret_store::fingerprint(root, &draft.provider_id, secret),
            masked_value: credentials::mask(secret),
            home: SecretHome::Store(backend),
            updated_at: self.clock.now_iso(),
            id: draft.id,
            provider_id: draft.provider_id,
            label: draft.label,
            created_at: draft.created_at,
        };
        if let Some(SecretHome::Store(old)) = previous
            && *old != backend
        {
            file.schedule_removal(&PendingRemoval {
                backend: *old,
                provider_id: record.provider_id.clone(),
                id: record.id.clone(),
            });
        }
        file.put(&record);
        let path = root.join(CREDENTIALS_FILE);
        if let Err(error) = file.save(&path) {
            if previous.is_none() {
                if let Some(vault) = vault {
                    let _ = self
                        .secrets
                        .vault_call(move || vault.delete(&vault_id))
                        .await;
                } else if let Some(target) = &target {
                    let _ = self.secrets.remove(&target.store, &key).await;
                }
            }
            return Err(error.into());
        }
        self.flush_removals(root, file).await;
        Ok(record.view())
    }

    async fn write_sealed_credential(
        &self,
        root: &Path,
        file: &mut CredentialsFile,
        draft: CredentialDraft,
        secret: &str,
    ) -> Result<CredentialView, CredentialError> {
        let root = root.to_owned();
        let mut updated = file.clone();
        let secret = SecretText::new(secret.to_owned());
        let now = self.clock.now_iso();
        let (updated, view) = tokio::task::spawn_blocking(move || {
            let key = format!("{}/{}", draft.provider_id, draft.id);
            butler_log::register_secret_for(
                &format!("credential:{}:{}", draft.provider_id, draft.id),
                secret.expose(),
            );
            let old =
                sealed::update_map(|map| Some(map.insert(key.clone(), secret.expose().to_owned())))
                    .map_err(CredentialStoreError::Sealed)?
                    .flatten();
            let record = CredentialRecord {
                fingerprint: secret_store::fingerprint(&root, &draft.provider_id, secret.expose()),
                masked_value: credentials::mask(secret.expose()),
                home: SecretHome::Store(SecretBackend::FallbackFile),
                updated_at: now,
                id: draft.id,
                provider_id: draft.provider_id,
                label: draft.label,
                created_at: draft.created_at,
            };
            updated.put(&record);
            if let Err(error) = updated.save(&root.join(CREDENTIALS_FILE)) {
                sealed::update_map(|map| {
                    if let Some(old) = old {
                        map.insert(key, old);
                    } else {
                        map.remove(&key);
                    }
                    Some(())
                })
                .map_err(CredentialStoreError::Sealed)?;
                return Err(CredentialError::from(error));
            }
            Ok((updated, record.view()))
        })
        .await
        .map_err(CredentialStoreError::Interrupted)??;
        *file = updated;
        Ok(view)
    }

    /// The key of `record`, read from its store now; it is not kept.
    pub(super) async fn credential_secret(
        &self,
        root: &Path,
        record: &CredentialRecord,
    ) -> Result<SecretText, CredentialError> {
        if sealed::is_enabled() {
            return sealed_secret(record).await;
        }
        let backend = match &record.home {
            SecretHome::Plaintext(secret) => {
                butler_log::register_secret_for(
                    &format!("credential:{}:{}", record.provider_id, record.id),
                    secret.expose(),
                );
                return Ok(SecretText::new(secret.expose().into()));
            }
            SecretHome::Store(backend) => *backend,
        };
        let secret = if let Some(vault) = self.secrets.vault(root).await? {
            let id = secret_store::vault_id(&record.provider_id, &record.id);
            self.secrets.vault_call(move || vault.get(&id)).await?
        } else {
            let store = self.secrets.holding(root, backend).await?;
            let key = secret_store::key(root, backend, &record.provider_id, &record.id)
                .map_err(|error| CredentialError::Store(error.into()))?;
            self.secrets.get(&store, &key).await?
        }
        .ok_or(CredentialError::SecretMissing)?;
        butler_log::register_secret_for(
            &format!("credential:{}:{}", record.provider_id, record.id),
            secret.expose(),
        );
        Ok(secret)
    }

    /// Carries out the journaled removals of `file` (under `root`) and saves
    /// what is done; a removal that fails stays journaled for the next
    /// change or start. An entry a record uses again is never removed.
    /// Returns how many removals are still pending.
    pub(super) async fn flush_removals(&self, root: &Path, file: &mut CredentialsFile) -> usize {
        let pending = file.pending_removals();
        if pending.is_empty() {
            return 0;
        }
        let known = self.registration_catalog();
        let records = file.records(&known, self.clock.as_ref());
        let mut done = Vec::new();
        for removal in &pending {
            let in_use = records.iter().any(|record| {
                record.id == removal.id
                    && record.provider_id == removal.provider_id
                    && stored_in(record, removal.backend)
            });
            let drop_vault_item = !records
                .iter()
                .any(|record| record.id == removal.id && record.provider_id == removal.provider_id);
            if in_use || self.remove_secret(root, removal, drop_vault_item).await {
                done.push(removal.clone());
            }
        }
        if !done.is_empty() {
            file.finish_removals(&done);
            if file.save(&root.join(CREDENTIALS_FILE)).is_err() {
                return pending.len();
            }
        }
        pending.len() - done.len()
    }

    /// Removes one store entry; true when it is gone (or never was).
    async fn remove_secret(
        &self,
        root: &Path,
        removal: &PendingRemoval,
        drop_vault_item: bool,
    ) -> bool {
        if sealed::is_enabled() {
            return remove_sealed_secret(removal, drop_vault_item).await;
        }
        if drop_vault_item {
            match self.secrets.vault(root).await {
                Ok(Some(vault)) => {
                    let id = secret_store::vault_id(&removal.provider_id, &removal.id);
                    if self
                        .secrets
                        .vault_call(move || vault.delete(&id))
                        .await
                        .is_err()
                    {
                        return false;
                    }
                }
                Ok(None) => (),
                Err(_) => return false,
            }
        }
        let Ok(key) = secret_store::key(root, removal.backend, &removal.provider_id, &removal.id)
        else {
            return true;
        };
        match self.secrets.holding(root, removal.backend).await {
            Ok(store) => self.secrets.remove(&store, &key).await.is_ok(),
            Err(_) => false,
        }
    }

    /// Takes the credentials file's change lock under `root` and loads it.
    pub(super) async fn open_credentials(
        &self,
        root: &Path,
    ) -> Result<(butler_platform::secrets::ChangeLock, CredentialsFile), CredentialError> {
        let path = root.join(CREDENTIALS_FILE);
        let lock = CredentialsFile::lock(&path).await?;
        let file = if butler_platform::secure_fs::OWNER_ONLY {
            CredentialsFile::load(&path)?
        } else {
            tokio::task::spawn_blocking(move || CredentialsFile::load(&path))
                .await
                .map_err(|_| {
                    ModelCatalogError::rejected("The saved API keys could not be read.")
                })??
        };
        Ok((lock, file))
    }
}

/// Whether `record` keeps its key in `backend`.
fn stored_in(record: &CredentialRecord, backend: SecretBackend) -> bool {
    matches!(record.home, SecretHome::Store(stored) if stored == backend)
}

async fn sealed_secret(record: &CredentialRecord) -> Result<SecretText, CredentialError> {
    let key = format!("{}/{}", record.provider_id, record.id);
    let secret = tokio::task::spawn_blocking(move || Ok(sealed::read_map()?.remove(&key)))
        .await
        .map_err(CredentialStoreError::Interrupted)?
        .map_err(CredentialStoreError::Sealed)?
        .ok_or(CredentialError::SecretMissing)?;
    butler_log::register_secret_for(
        &format!("credential:{}:{}", record.provider_id, record.id),
        &secret,
    );
    Ok(SecretText::new(secret))
}

async fn remove_sealed_secret(removal: &PendingRemoval, unused: bool) -> bool {
    if !unused {
        return true;
    }
    let key = format!("{}/{}", removal.provider_id, removal.id);
    tokio::task::spawn_blocking(move || sealed::update_map(|map| map.remove(&key)))
        .await
        .is_ok_and(|result| result.is_ok())
}
