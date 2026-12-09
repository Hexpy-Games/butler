//! Source native-Butler startup facts and the one default-session binding.

mod app;
mod headless_browser;
mod local_admin;
pub(crate) mod local_credentials;
mod session;

use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::host::installation::ResolvedInstallation;
use crate::host::runtime::storage_bootstrap::is_unsupported_legacy_data;
use butler_models::models::{default_model_at, parse_model_ref};
use butler_turn::btcc::BtccError;
use butler_turn::workspace::StoredSessionBinding;
use local_credentials::CredentialFiles;

pub(crate) use app::{
    AppCapturedDependencies, AppServiceConfiguration, remote_requested, remote_socket_path,
};
pub(crate) use local_credentials::data_folder_token;

pub(crate) struct ServiceBootstrap {
    pub(crate) binding: StoredSessionBinding,
    /// Only a new registration emits source's session_status event.
    pub(crate) newly_registered: bool,
}

pub(crate) struct ServiceConfiguration {
    pub(crate) app: AppServiceConfiguration,
    pub(crate) installation: ResolvedInstallation,
    pub(crate) data_root: PathBuf,
    pub(crate) requested_data_root: PathBuf,
    pub(crate) provider_id: String,
    default_binding_model_ref: String,
    user_home: PathBuf,
    projects: Vec<(String, String)>,
}

impl ServiceConfiguration {
    pub(crate) fn capture(
        explicit_data: Option<&str>,
        user_home: &Path,
        installation: &ResolvedInstallation,
    ) -> Result<Self, BtccError> {
        let requested_data = requested_data(explicit_data, user_home);
        let data_root = installation
            .validate_data_root(&requested_data)
            .map_err(|message| {
                BtccError::relayed("native_path_configuration_invalid", message.to_string())
                    .with_source(message)
            })?;
        let config = read_butler_config(&data_root);
        let default_binding_model_ref = default_model_at(&data_root)
            .map_err(|error| BtccError::relayed("default_model_unavailable", error.to_string()))?;
        let provider_id = parse_model_ref(&default_binding_model_ref).provider_id;
        if !matches!(
            provider_id.as_str(),
            "openai"
                | "anthropic"
                | "google"
                | "xai"
                | "deepseek"
                | "upstage"
                | "motif"
                | "qwen"
                | "kimi"
                | "zai"
                | "zai-api"
                | "opencode-go"
                | "local"
                | "agy"
                | "claude-subscription"
        ) {
            return Err(BtccError::relayed(
                "provider_adapter_not_registered",
                format!("provider_adapter_not_registered:{provider_id}"),
            ));
        }
        let projects = config
            .get("projects")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|project| {
                Some((
                    project.get("path")?.as_str()?.to_owned(),
                    project.get("name")?.as_str()?.to_owned(),
                ))
            })
            .collect();
        let app = AppServiceConfiguration::capture(&data_root);
        app.validate()?;
        Ok(Self {
            app,
            installation: installation.clone(),
            data_root,
            requested_data_root: requested_data,
            provider_id,
            default_binding_model_ref,
            user_home: user_home.to_path_buf(),
            projects,
        })
    }

    /// Create credentials only after the service has reserved its App listener.
    pub(crate) fn initialize_app_credentials(&mut self) {
        let files = if is_unsupported_legacy_data(&self.data_root) {
            CredentialFiles::ReadOnly
        } else {
            CredentialFiles::CreateMissing
        };
        self.app.initialize_credentials(&self.data_root, files);
    }

    pub(in crate::host) fn validate_workspace(&self, workspace: &Path) -> Result<(), BtccError> {
        self.installation
            .validate_workspace_root(workspace)
            .map_err(|message| {
                BtccError::relayed(
                    "native_workspace_configuration_invalid",
                    message.to_string(),
                )
                .with_source(message)
            })
    }
}

/// The queued app Turn must use the binding persisted at startup, including a
/// model restored from an existing session rather than the current config.
pub(crate) fn require_model_ref(binding: &StoredSessionBinding) -> Result<&str, BtccError> {
    let value = binding.model_ref.as_str();
    if butler_core::public_text::trim_js_whitespace(value).is_empty() {
        return Err(BtccError::relayed(
            "butler_model_binding_missing",
            "Stored Butler session has no model binding",
        ));
    }
    if !value.contains('/') {
        return Err(BtccError::relayed(
            "butler_model_binding_not_canonical",
            "Stored Butler model binding is not canonical",
        ));
    }
    Ok(value)
}

fn source_path(explicit: Option<&str>, name: &str) -> Option<PathBuf> {
    explicit
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var(name)
                .ok()
                .filter(|value| !value.is_empty())
                .map(PathBuf::from)
        })
}

pub(crate) const DATA_CONFIG: &str = butler_platform::data_paths::CONFIG;

fn read_butler_config(data_root: &Path) -> Value {
    std::fs::read(data_root.join(DATA_CONFIG))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_else(|| Value::Object(Default::default()))
}

pub(crate) fn requested_data(explicit: Option<&str>, home: &Path) -> PathBuf {
    source_path(explicit, "BUTLER_DATA").unwrap_or_else(|| default_data(home))
}

/// The data root with every data-root override unset.
pub(crate) fn default_data(home: &Path) -> PathBuf {
    home.join(".butler")
}
