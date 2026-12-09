//! API keys: checking a key with its provider without storing it and
//! storing it under a generated name (first-run setup, #230); listing,
//! replacing and deleting saved keys (#217). Keys are kept in the OS
//! credential store; the credentials file holds only their metadata.

use butler_platform::secrets::SecretText;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use butler_gateway::gateway::{
    AppCredentialReplaceInput, AppProviderKeyInput, GatewayApplicationError,
    ProviderKeyVerificationView, ReplacedCredentialView, SavedCredentialView, SavedProviderKey,
};
use butler_models::models::{
    ComputerModels, CredentialError, CredentialList, DeletedCredential, DeviceSshKey,
    ModelCatalogError, ModelConfiguration, ProviderKeyCheckError, ProviderKeySaveError,
};

/// Checks `input.api_key` with its provider; nothing is stored.
pub(super) async fn verify(
    configuration: &ModelConfiguration,
    input: &AppProviderKeyInput,
) -> Result<ProviderKeyVerificationView, GatewayApplicationError> {
    let check = configuration
        .check_provider_key(&input.provider_id, &input.api_key)
        .await
        .map_err(|error| key_check_error(&error))?;
    Ok(ProviderKeyVerificationView {
        valid: true,
        verified: check.verified,
        models: check.models,
    })
}

/// Stores `input.api_key`, reusing the saved credential when the provider
/// already has this key.
pub(super) async fn save(
    configuration: &ModelConfiguration,
    input: &AppProviderKeyInput,
    root: &Path,
) -> Result<SavedCredentialView, GatewayApplicationError> {
    let saved = configuration
        .save_provider_key(&input.provider_id, &input.api_key, root)
        .await
        .map_err(|error| match error {
            ProviderKeySaveError::Invalid(invalid) => key_check_error(&invalid),
            ProviderKeySaveError::Storage(_) => save_storage_error(error),
            ProviderKeySaveError::Rejected(_) => GatewayApplicationError::Public {
                status: 400,
                code: "provider_credential_save_failed".into(),
                message: error.to_string(),
                source: None,
            },
        })?;
    Ok(SavedCredentialView {
        credential: saved.credential,
        created: saved.created,
    })
}

fn save_storage_error(error: ProviderKeySaveError) -> GatewayApplicationError {
    use butler_models::models::CredentialStoreError;
    if let ProviderKeySaveError::Storage(ModelCatalogError::Storage { source, .. }) = &error
        && let Some(CredentialStoreError::Sealed(sealed)) =
            source.downcast_ref::<CredentialStoreError>()
    {
        return GatewayApplicationError::Public {
            status: 409,
            code: sealed.code().into(),
            message: sealed.to_string(),
            source: None,
        };
    }
    GatewayApplicationError::internal_from(error)
}

/// The saved keys, masked, and where new keys go.
pub(super) async fn list(
    configuration: &ModelConfiguration,
    root: &Path,
) -> Result<CredentialList, GatewayApplicationError> {
    configuration
        .list_provider_credentials(root)
        .await
        .map_err(credential_error)
}

pub(super) async fn saved_key(
    configuration: &ModelConfiguration,
    name: &str,
    root: &Path,
) -> Result<SavedProviderKey, GatewayApplicationError> {
    let (provider_id, api_key) = configuration
        .saved_provider_key(name, root)
        .await
        .map_err(credential_error)?;
    Ok(SavedProviderKey {
        provider_id,
        api_key,
    })
}

pub(super) fn computer_model(
    configuration: &ModelConfiguration,
    credential_id: Option<&str>,
    root: &Path,
) -> Result<ComputerModels, GatewayApplicationError> {
    Ok(ComputerModels {
        model: configuration
            .computer_model(root, credential_id)
            .map_err(credential_error)?,
        keys: configuration
            .computer_keys(root)
            .map_err(credential_error)?,
    })
}

pub(super) async fn computer_key(
    configuration: &ModelConfiguration,
    id: &str,
    root: &Path,
) -> Result<SecretText, GatewayApplicationError> {
    configuration
        .computer_identity(id, root, false)
        .await
        .map_err(credential_error)
}

pub(super) async fn device_ssh_key(
    setup: Arc<super::SetupInner>,
    create: Option<DeviceSshKey>,
) -> Result<Option<DeviceSshKey>, GatewayApplicationError> {
    let configuration = setup.configuration.clone();
    let root = tokio::task::spawn_blocking(move || {
        let root = setup.validated_root()?;
        let record = setup
            .installation
            .validate_data_root(&root.join("auth/device-ssh-key.json"))
            .map_err(|source| super::unsafe_model_path().with_source(source))?;
        if !record.starts_with(&root) {
            return Err(super::unsafe_model_path());
        }
        Ok(root)
    })
    .await
    .map_err(|_| GatewayApplicationError::internal())??;
    configuration
        .device_ssh_key(&root, create)
        .await
        .map_err(credential_error)
}

pub(super) async fn computer_environment(
    configuration: &ModelConfiguration,
    id: &str,
    root: &Path,
) -> Result<BTreeMap<String, SecretText>, GatewayApplicationError> {
    configuration
        .computer_environment(id, root)
        .await
        .map_err(credential_error)
}

pub(super) async fn save_computer_environment(
    configuration: &ModelConfiguration,
    id: &str,
    root: &Path,
    values: BTreeMap<String, SecretText>,
) -> Result<(), GatewayApplicationError> {
    configuration
        .save_computer_environment(id, root, values)
        .await
        .map_err(credential_error)
}

pub(super) async fn delete_computer_key(
    configuration: &ModelConfiguration,
    id: &str,
    root: &Path,
) -> Result<(), GatewayApplicationError> {
    configuration
        .delete_computer_identity(id, root)
        .await
        .map_err(credential_error)
}

/// Replaces the key of the saved credential `name`.
pub(super) async fn replace(
    configuration: &ModelConfiguration,
    name: &str,
    input: &AppCredentialReplaceInput,
    root: &Path,
) -> Result<ReplacedCredentialView, GatewayApplicationError> {
    let credential = configuration
        .replace_provider_credential(name, &input.api_key, input.verify, root)
        .await
        .map_err(credential_error)?;
    Ok(ReplacedCredentialView { credential })
}

/// Deletes the saved credential `name` and its key.
pub(super) async fn delete(
    configuration: &ModelConfiguration,
    name: &str,
    force: bool,
    root: &Path,
) -> Result<DeletedCredential, GatewayApplicationError> {
    configuration
        .delete_provider_credential(name, force, root)
        .await
        .map_err(credential_error)
}

/// A key operation's public error: a stable code, a plain message, never
/// the key.
fn credential_error(error: CredentialError) -> GatewayApplicationError {
    let status = match &error {
        CredentialError::Check(check) => return key_check_error(check),
        CredentialError::NotFound => 404,
        CredentialError::Ambiguous
        | CredentialError::InUse { .. }
        | CredentialError::InUseByDefault { .. }
        | CredentialError::ComputerEnvStoreUnavailable
        | CredentialError::SecretMissing
        | CredentialError::File(ModelCatalogError::Rejected(_)) => 409,
        CredentialError::Store(_) => 503,
        CredentialError::File(_) => return GatewayApplicationError::internal_from(error),
    };
    GatewayApplicationError::Public {
        status,
        code: error.code().into(),
        message: error.to_string(),
        source: Some(std::sync::Arc::new(error)),
    }
}

/// The public error of a rejected key: the stable code and a plain
/// message; the key never appears in either.
fn key_check_error(error: &ProviderKeyCheckError) -> GatewayApplicationError {
    let status = match error {
        ProviderKeyCheckError::InvalidKey | ProviderKeyCheckError::NoAccess => 422,
        ProviderKeyCheckError::RateLimited => 429,
        ProviderKeyCheckError::Network { .. }
        | ProviderKeyCheckError::ProviderUnavailable { .. } => 502,
        ProviderKeyCheckError::UnsupportedProvider | ProviderKeyCheckError::MalformedKey => 400,
    };
    GatewayApplicationError::Public {
        status,
        code: error.code().into(),
        message: error.to_string(),
        source: None,
    }
}
