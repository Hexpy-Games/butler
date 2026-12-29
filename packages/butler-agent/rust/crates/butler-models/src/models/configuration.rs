//! Fresh filesystem facts and request-owned snapshots of shared catalog construction.

mod vault_items;
pub use vault_items::vault_legacy_items;
mod reset_secrets;
pub use reset_secrets::reset_secret_keys;
mod metadata;
pub use metadata::ModelContextMetadataRead;

mod custom_image_models;
mod image_model;
pub use image_model::{ImageModelError, ImageModelSelection, ResolvedImageModel};
mod admission;
mod auth;
mod catalog_cache;
pub mod chatgpt;
mod computer_environment_store;
mod computer_keys;
mod device_ssh_key;
pub use device_ssh_key::DeviceSshKey;
mod credential_admin;
mod credential_migration;
mod credential_vault;
mod credentials;
mod defaults;
mod discovery;
mod environment;
mod key_check;
mod local_context;
mod local_credentials;
mod local_image_startup;
mod logging;
mod mcp;
mod mcp_secrets;
pub use mcp_secrets::{McpSecretStore, clean_secret_key, is_literal_source, secret_id};
pub(crate) use mcp_secrets::{stored_secret_refs, stored_secret_refs_from_value};
mod mutations;
mod proactive;
mod probes;
mod provider;
mod quota;
mod read;
pub mod sealed;
mod secret_store;
mod settings;
pub use proactive::QuietHours;
mod setup;
mod store_policy;

pub(crate) use auth::AuthError as ModelAuthError;
pub use auth::{generate_pkce_verifier, pkce_challenge};
pub use butler_platform::secrets::{SecretBackend, SecretStoreMode};
pub use computer_keys::{ComputerKey, ComputerModels};
pub use credential_admin::{
    ComputerModel, CredentialError, CredentialList, CredentialListItem, CredentialStoreView,
    DeletedCredential,
};
pub use credential_migration::{
    CredentialFileSummary, CredentialMigrationFailure, CredentialMigrationReport,
    credential_file_summary,
};
pub use discovery::DiscoveredLocalModel;
pub(crate) use discovery::LocalModelDiscoveryResult;
pub use key_check::{ProviderKeyCheck, ProviderKeyCheckError};
pub use mcp::McpModelTarget;
pub use mutations::{HostedModelMutation, LocalModelMutation, ProviderCredentialMutation};
pub use secret_store::{CredentialStoreError, fallback_file};
pub use settings::SettingsError;
pub use setup::{ProviderKeySaveError, SavedProviderKey};
pub use store_policy::{
    CredentialStorePolicy, FileOverride, SecretStoreFacts, StoreReason, credential_store_policy,
    vault_uses_system_store,
};

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Arc,
};

use butler_log::http::Client;
use serde_json::Value;

use super::{
    LocalModelConfig, LocalModelPlatform, ModelCatalog, ModelCatalogError, ModelCatalogSnapshot,
    ModelCatalogSnapshotInput, ModelProviderMetadata, RegisteredHostedModelConfig,
    external_cli_model_metadata, normalize_hosted_api_base_url, normalize_local_model_config,
    normalize_registered_hosted_model, registered_hosted_model_metadata,
};
use butler_core::configuration::ConfigurationWrites;
use butler_core::locale::LocaleCollation;

use credentials::{CREDENTIALS_FILE, CredentialRecord};
use environment::merge_private_auth_environment;
use read::{array, configured_default, first_by_key, read_object, read_object_sync, text};
use secret_store::ProviderSecrets;

pub trait ModelConfigurationClock: Send + Sync {
    fn now_iso(&self) -> String;
    fn now_epoch_millis(&self) -> i64;
}

/// Host-resolved process facts. No model request can mutate the environment.
#[derive(Clone, Default)]
pub struct ModelConfigurationEnvironment {
    pub openai_model: Option<String>,
    pub openai_reasoning_effort: Option<String>,
    pub retry_attempts: Option<String>,
    pub provider_retry_base_delay_ms: Option<String>,
    pub openai_api_key: Option<String>,
    pub openai_base_url: Option<String>,
    pub provider_round_timeout_ms: Option<String>,
    pub provider_round_idle_timeout_ms: Option<String>,
    pub openai_prompt_cache_key_prefix: Option<String>,
    pub openai_prompt_cache_retention: Option<String>,
    pub chatgpt_api_base_url: Option<String>,
    pub chatgpt_codex_api_base_url: Option<String>,
    pub chatgpt_auth_issuer: Option<String>,
    pub chatgpt_auth_dir: Option<PathBuf>,
    pub chatgpt_oauth_port: Option<String>,
    pub chatgpt_codex_oauth_port: Option<String>,
    pub oauth_callback_bind_host: Option<String>,
    pub oauth_no_browser: Option<String>,
    pub os_platform: Option<String>,
    pub os_release: Option<String>,
    pub os_arch: Option<String>,
    pub hosted_provider_base_urls: HashMap<String, String>,
    /// The host facts that pick where API keys are kept (see
    /// `store_policy`): the production host captures them
    /// ([`SecretStoreFacts::capture`]); the `Default` (unsigned, no
    /// override) keeps keys in the owner-only file, so a test never touches
    /// the user's credential store.
    pub secret_store: SecretStoreFacts,
}

pub struct ModelConfiguration {
    data_root: PathBuf,
    environment: ModelConfigurationEnvironment,
    clock: Arc<dyn ModelConfigurationClock>,
    catalog: Arc<ModelCatalog>,
    collation: Arc<LocaleCollation>,
    registration_catalog: parking_lot::RwLock<Arc<ModelCatalogSnapshot>>,
    catalog_cache: catalog_cache::Cache,
    client: Client,
    /// Models whose server lists them without a size are not asked again in this run.
    unstated_sizes: parking_lot::Mutex<std::collections::HashSet<(String, String)>>,
    configuration_writes: Arc<ConfigurationWrites>,
    secrets: ProviderSecrets,
    chatgpt_authority: Arc<chatgpt::authority::ChatGptAuthority>,
    chatgpt_models: chatgpt::models::Cache,
    account_revision: tokio::sync::watch::Sender<u64>,
    catalog_revision: tokio::sync::watch::Sender<u64>,
    quota_configuration: quota::Configuration,
    quota_sink: parking_lot::RwLock<Option<Arc<dyn super::ProviderQuotaSink>>>,
}

/// Raw config and credentials never implement Debug or Serialize. Request
/// consumers borrow the exact selected secret; listing exposes masked views.
pub struct ModelConfigurationRead {
    pub config: Value,
    pub catalog: ModelCatalogSnapshot,
    pub local: Vec<LocalModelConfig>,
    pub registered: Vec<RegisteredHostedModelConfig>,
    credentials: Vec<CredentialRecord>,
    local_credentials: HashMap<String, String>,
    default_connection: Option<RegisteredHostedModelConfig>,
}

pub struct ModelMetadataRead {
    pub config: Value,
    pub catalog: ModelCatalogSnapshot,
}

impl ModelConfigurationRead {
    /// The saved key `id` of `provider` (its metadata; the key itself is
    /// read from its store only when a request needs it).
    fn credential(&self, id: &str, provider: &str) -> Option<&CredentialRecord> {
        self.credentials
            .iter()
            .find(|record| record.id == id && record.provider_id == provider)
    }

    pub(crate) fn local_credential_secret(&self, model_ref: &str) -> Option<&str> {
        self.local_credentials.get(model_ref).map(String::as_str)
    }
}

impl ModelConfiguration {
    pub fn new(
        data_root: PathBuf,
        environment: ModelConfigurationEnvironment,
        clock: Arc<dyn ModelConfigurationClock>,
        catalog: Arc<ModelCatalog>,
        collation: Arc<LocaleCollation>,
        client: Client,
        configuration_writes: Arc<ConfigurationWrites>,
    ) -> Result<Self, ModelCatalogError> {
        let registration_catalog =
            Self::registration_snapshot(catalog.current(), clock.now_iso(), &collation)?;
        if let Some(secret) = &environment.openai_api_key {
            butler_log::register_secret_for("environment:openai", secret);
        }
        logging::register_environment_endpoints(&environment);
        let secrets = ProviderSecrets::new(environment.secret_store);
        let chatgpt_authority = Arc::new(chatgpt::authority::ChatGptAuthority::new(
            environment.chatgpt_auth_issuer.as_deref(),
        ));
        Ok(Self {
            chatgpt_models: chatgpt::models::Cache::default(),
            chatgpt_authority,
            account_revision: tokio::sync::watch::channel(0).0,
            catalog_revision: tokio::sync::watch::channel(0).0,
            quota_configuration: quota::Configuration::default(),
            quota_sink: parking_lot::RwLock::default(),
            unstated_sizes: parking_lot::Mutex::default(),
            data_root,
            environment,
            clock,
            catalog,
            collation,
            registration_catalog: parking_lot::RwLock::new(Arc::new(registration_catalog)),
            catalog_cache: catalog_cache::Cache::default(),
            client,
            configuration_writes,
            secrets,
        })
    }

    fn registration_snapshot(
        current: Arc<super::StaticCatalog>,
        generated_at: String,
        collation: &LocaleCollation,
    ) -> Result<ModelCatalogSnapshot, ModelCatalogError> {
        ModelCatalogSnapshot::new(
            current,
            ModelCatalogSnapshotInput {
                configured_local: Vec::new(),
                extra_models: Vec::new(),
                registered_models: Vec::new(),
                credential_views: Vec::new(),
                default_model_ref: None,
                generated_at,
            },
            collation,
        )
    }

    pub(super) fn registration_catalog(&self) -> Arc<ModelCatalogSnapshot> {
        self.registration_catalog.read().clone()
    }

    pub fn catalog_revision(&self) -> tokio::sync::watch::Receiver<u64> {
        self.catalog_revision.subscribe()
    }

    /// Saves an applicable publication before making it visible. Call from `spawn_blocking`.
    pub fn replace_catalog(
        &self,
        bytes: &[u8],
        save: impl FnOnce(&[u8]) -> std::io::Result<()>,
    ) -> Result<bool, ModelCatalogError> {
        let registration = self.registration_catalog.upgradable_read();
        let Some(next) = self.catalog.combined(bytes)? else {
            return Ok(false);
        };
        let snapshot =
            Self::registration_snapshot(next.clone(), self.clock.now_iso(), &self.collation)?;
        save(bytes).map_err(|error| ModelCatalogError::Storage {
            message: "Could not save model catalog.",
            source: Box::new(error),
        })?;
        let mut registration = parking_lot::RwLockUpgradableReadGuard::upgrade(registration);
        self.catalog.set(next);
        *registration = Arc::new(snapshot);
        self.catalog_revision
            .send_modify(|value| *value = value.wrapping_add(1));
        Ok(true)
    }

    pub fn image_output_models(&self) -> Vec<ModelProviderMetadata> {
        self.catalog.image_output_models()
    }

    pub fn fresh_default_model(&self) -> String {
        self.catalog
            .default_preset(&Value::Null, &Value::Null)
            .model
    }

    pub async fn read(&self) -> Result<ModelConfigurationRead, ModelCatalogError> {
        self.read_from(&self.data_root).await
    }

    async fn read_from(&self, root: &Path) -> Result<ModelConfigurationRead, ModelCatalogError> {
        let config_path = root.join("butler.config.json");
        let credential_path = root.join(CREDENTIALS_FILE);
        let (config, credential_file, local_credentials) = tokio::join!(
            read_object(&config_path),
            read_object(&credential_path),
            local_credentials::read(root),
        );
        let local_credentials = local_credentials?;
        let known = self.registration_catalog();
        let local = self.local_models(&config);
        let local_metadata: Vec<ModelProviderMetadata> = local.iter().map(Into::into).collect();
        let registered = first_by_key(
            array(config.pointer("/models/registered"))
                .iter()
                .filter_map(|value| {
                    normalize_registered_hosted_model(value, &known, &self.clock.now_iso())
                }),
            |value| value.model_ref.clone(),
        );
        let credentials = credentials::read(&credential_file, &known, self.clock.as_ref());
        let default_preset = known
            .static_catalog
            .configured_preset(&config, &credential_file);
        let default_connection = defaults::routine_registration(
            &default_preset.model,
            &registered,
            &credentials,
            &known,
        );
        let default_model = configured_default(&config)
            .map(str::to_owned)
            .unwrap_or(default_preset.model);
        drop(credential_file);
        let credential_views = credentials
            .iter()
            .map(CredentialRecord::view)
            .collect::<Vec<_>>();
        let probes = probes::read(&config);
        let codex_url = self
            .environment
            .chatgpt_api_base_url
            .as_ref()
            .and_then(|value| normalize_hosted_api_base_url(Some(&Value::String(value.clone()))));
        let hosted_metadata = registered_hosted_model_metadata(
            &registered,
            &known,
            &credential_views,
            &probes,
            codex_url.as_deref(),
        );
        let registered_metadata = connected_models(hosted_metadata, &local_metadata, &known);
        let catalog = self.catalog_cache.snapshot(
            known.static_catalog.clone(),
            ModelCatalogSnapshotInput {
                configured_local: local_metadata.clone(),
                extra_models: local_metadata,
                registered_models: registered_metadata,
                credential_views,
                default_model_ref: Some(default_model),
                generated_at: self.clock.now_iso(),
            },
            &self.collation,
        )?;
        Ok(ModelConfigurationRead {
            config,
            catalog,
            local,
            registered,
            credentials,
            local_credentials,
            default_connection,
        })
    }

    fn sizing_catalog(
        &self,
        root: &Path,
        known: &ModelCatalogSnapshot,
    ) -> Result<ModelCatalogSnapshot, ModelCatalogError> {
        let config = read_object_sync(&root.join("butler.config.json"));
        let local = self.local_models(&config);
        let local_metadata = local.iter().map(Into::into).collect::<Vec<_>>();
        let registered = first_by_key(
            array(config.pointer("/models/registered"))
                .iter()
                .filter_map(|value| {
                    normalize_registered_hosted_model(value, known, &self.clock.now_iso())
                }),
            |value| value.model_ref.clone(),
        );
        let probes = probes::read(&config);
        let codex_url = self
            .environment
            .chatgpt_api_base_url
            .as_ref()
            .and_then(|value| normalize_hosted_api_base_url(Some(&Value::String(value.clone()))));
        let hosted_metadata = registered_hosted_model_metadata(
            &registered,
            known,
            &[],
            &probes,
            codex_url.as_deref(),
        );
        let registered_metadata = connected_models(hosted_metadata, &local_metadata, known);
        self.catalog_cache.snapshot(
            known.static_catalog.clone(),
            ModelCatalogSnapshotInput {
                configured_local: local_metadata.clone(),
                extra_models: local_metadata,
                registered_models: registered_metadata,
                credential_views: Vec::new(),
                default_model_ref: Some(
                    configured_default(&config)
                        .map(str::to_owned)
                        .unwrap_or_else(|| {
                            known
                                .static_catalog
                                .configured_preset(
                                    &config,
                                    &read_object_sync(&root.join(CREDENTIALS_FILE)),
                                )
                                .model
                        }),
                ),
                generated_at: self.clock.now_iso(),
            },
            &self.collation,
        )
    }

    fn local_models(&self, config: &Value) -> Vec<LocalModelConfig> {
        let raw = config
            .pointer("/models/local")
            .filter(|value| value.is_array())
            .or_else(|| config.get("localModels"));
        first_by_key(
            array(raw)
                .iter()
                .filter_map(|value| normalize_local_model_config(value, &self.clock.now_iso())),
            |value| value.model_ref.clone(),
        )
    }

    /// Resolve the same private OpenAI/Codex auth used by model requests for
    /// provider-owned public web search. Secrets stay inside the Models port.
    pub async fn resolve_openai_auth_for_web_search(
        &self,
        private_environment: &HashMap<String, String>,
    ) -> Result<crate::models::ProviderAuth, ModelAuthError> {
        let mut environment = self.environment.clone();
        merge_private_auth_environment(&mut environment, private_environment);
        auth::AuthOwner {
            data_root: &self.data_root,
            environment: &environment,
            clock: &self.clock,
            revision: &self.account_revision,
        }
        .resolve_openai()
        .await
    }

    pub async fn discover_local_models(
        &self,
        server_url: &str,
        platform: LocalModelPlatform,
        model_ref: Option<&str>,
        api_key: Option<&str>,
        root: Option<&Path>,
    ) -> Result<LocalModelDiscoveryResult, ModelCatalogError> {
        let (_, api_base_url) = discovery::normalize_server(server_url)?;
        let root = root.unwrap_or(&self.data_root);
        let api_key = if let Some(api_key) = api_key {
            Some(api_key.to_owned())
        } else if let Some(model_ref) = model_ref {
            let config = read_object(&root.join("butler.config.json")).await;
            let saved = self
                .local_models(&config)
                .into_iter()
                .find(|model| model.model_ref == model_ref && model.api_base_url == api_base_url);
            if let Some(saved) = saved {
                let mut secrets = local_credentials::read(root).await?;
                secrets.remove(&saved.model_ref)
            } else {
                None
            }
        } else {
            None
        };
        let client = butler_log::http::external(butler_log::http::Purpose::new("model_discovery"))
            .redirect(butler_log::http::RedirectPolicy::none())
            .build()
            .map_err(|source| ModelCatalogError::Storage {
                message: "Local model discovery could not start.",
                source: source.into(),
            })?;
        discovery::discover(&client, server_url, platform, api_key.as_deref()).await
    }
}

fn connected_models(
    mut hosted: Vec<ModelProviderMetadata>,
    local: &[ModelProviderMetadata],
    catalog: &ModelCatalogSnapshot,
) -> Vec<ModelProviderMetadata> {
    if !hosted.is_empty() || !local.is_empty() {
        hosted.extend(external_cli_model_metadata(catalog));
        hosted.extend_from_slice(local);
    }
    hosted
}
