//! Computer identity storage and model keys available for sync.
use super::credential_admin::{ComputerModel, CredentialError, users};
use super::mutations::normalized_registered;
use super::secret_store::CredentialStoreError;
use super::{ModelConfiguration, read_object_sync, sealed, secret_store};
use crate::models::{ModelCatalogError, RegisteredHostedModelConfig, catalog::hosted_provider};
use butler_platform::{
    secrets::{SecretBackend, SecretText},
    secure_fs,
};
use butler_vault::vault::ItemKind;
use std::{collections::BTreeMap, fs, io, path::Path};
use tokio::task::spawn_blocking;

const HOMES: &str = "auth/computer-key-homes.json";

pub(super) fn homes(root: &Path) -> io::Result<BTreeMap<String, String>> {
    match fs::read(root.join(HOMES)) {
        Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(BTreeMap::new()),
        Err(error) => Err(error),
    }
}

pub(super) async fn read_homes(root: &Path) -> Result<BTreeMap<String, String>, CredentialError> {
    let folder = root.to_owned();
    spawn_blocking(move || homes(&folder))
        .await
        .map_err(CredentialStoreError::Interrupted)?
        .map_err(|source| ModelCatalogError::Storage {
            message: "Could not use the computer key homes file.",
            source: source.into(),
        })
        .map_err(CredentialError::from)
}

impl ModelConfiguration {
    pub async fn computer_identity(
        &self,
        id: &str,
        root: &Path,
        require_secure_store: bool,
    ) -> Result<SecretText, CredentialError> {
        let _write = self.configuration_writes.acquire().await;
        let mut homes = read_homes(root).await?;
        let stored = match homes.get(id).map(String::as_str) {
            Some("vault") => {
                let vault = self
                    .secrets
                    .vault(root)
                    .await?
                    .ok_or(CredentialError::SecretMissing)?;
                let vault_id = format!("computer_key/{id}");
                self.secrets
                    .vault_call(move || vault.get(&vault_id))
                    .await?
            }
            Some(home) => {
                let backend =
                    SecretBackend::from_name(home).ok_or(CredentialStoreError::ForeignStore)?;
                if require_secure_store && backend == SecretBackend::FallbackFile {
                    return Err(CredentialError::ComputerEnvStoreUnavailable);
                }
                let store = self.secrets.holding(root, backend).await?;
                let key = secret_store::key(root, backend, "computer_key", id)
                    .map_err(CredentialStoreError::from)?;
                let stored = self.secrets.get(&store, &key).await?;
                Some(stored.ok_or(CredentialError::SecretMissing)?)
            }
            None => None,
        };
        if let Some(identity) = stored {
            butler_log::register_secret(identity.expose());
            return Ok(identity);
        }
        let identity = sealed::new_identity();
        let home = if let Some(vault) = self.secrets.vault(root).await? {
            let vault_id = format!("computer_key/{id}");
            let value = SecretText::new(identity.expose().to_owned());
            self.secrets
                .vault_call(move || vault.put(&vault_id, ItemKind::ApiKey, value))
                .await?;
            "vault"
        } else {
            let target = self.secrets.target(root).await?;
            let backend = target.store.backend();
            if require_secure_store && backend == SecretBackend::FallbackFile {
                return Err(CredentialError::ComputerEnvStoreUnavailable);
            }
            let key = secret_store::key(root, backend, "computer_key", id)
                .map_err(CredentialStoreError::from)?;
            self.secrets
                .put(&target.store, &key, identity.expose())
                .await?;
            backend.as_str()
        };
        homes.insert(id.to_owned(), home.to_owned());
        let folder = root.to_owned();
        spawn_blocking(move || {
            secure_fs::create_private_dir_all(&folder.join("auth"))?;
            secure_fs::replace_private(
                &folder.join(HOMES),
                |file| Ok(serde_json::to_writer(file, &homes)?),
                std::convert::identity,
            )
        })
        .await
        .map_err(CredentialStoreError::Interrupted)?
        .map_err(|source| ModelCatalogError::Storage {
            message: "Could not use the computer key homes file.",
            source: source.into(),
        })?;
        butler_log::register_secret(identity.expose());
        Ok(identity)
    }

    pub async fn delete_computer_identity(
        &self,
        id: &str,
        root: &Path,
    ) -> Result<(), CredentialError> {
        let _write = self.configuration_writes.acquire().await;
        let mut homes = read_homes(root).await?;
        let Some(home) = homes.remove(id) else {
            return Ok(());
        };
        self.write_environment_item(id, root, &home, None).await?;
        if home == "vault" {
            let vault = self
                .secrets
                .vault(root)
                .await?
                .ok_or(CredentialError::SecretMissing)?;
            let vault_id = format!("computer_key/{id}");
            self.secrets
                .vault_call(move || vault.delete(&vault_id))
                .await?;
        } else {
            let backend =
                SecretBackend::from_name(&home).ok_or(CredentialStoreError::ForeignStore)?;
            let store = self.secrets.holding(root, backend).await?;
            let key = secret_store::key(root, backend, "computer_key", id)
                .map_err(CredentialStoreError::from)?;
            self.secrets.remove(&store, &key).await?;
        }
        let path = root.join(HOMES);
        spawn_blocking(move || {
            secure_fs::replace_private(
                &path,
                |file| Ok(serde_json::to_writer(file, &homes)?),
                std::convert::identity,
            )
        })
        .await
        .map_err(CredentialStoreError::Interrupted)?
        .map_err(|source| ModelCatalogError::Storage {
            message: "Could not use the computer key homes file.",
            source: source.into(),
        })?;
        Ok(())
    }
}

pub struct ComputerKey {
    pub credential_id: String,
    pub models: Vec<RegisteredHostedModelConfig>,
}

pub struct ComputerModels {
    pub model: ComputerModel,
    pub keys: Vec<ComputerKey>,
}

impl ModelConfiguration {
    pub fn computer_keys(&self, root: &Path) -> Result<Vec<ComputerKey>, CredentialError> {
        let config = read_object_sync(&root.join("butler.config.json"));
        let known = self.registration_catalog();
        let registered = normalized_registered(&config, &known, &self.clock.now_iso());
        Ok(self
            .saved_credentials(root, &known)
            .into_iter()
            .filter(|record| hosted_provider(&record.provider_id).is_some())
            .map(|record| ComputerKey {
                models: users(&registered, &record).cloned().collect(),
                credential_id: record.id,
            })
            .collect())
    }
}
