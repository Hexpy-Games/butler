use std::path::PathBuf;

use butler_gateway::gateway::GatewayApplicationError;

use super::SetupInner;

impl SetupInner {
    /// The data root, checked to be the selected DATA directory, with the
    /// files a key change writes inside it.
    pub(super) fn validated_root(&self) -> Result<PathBuf, GatewayApplicationError> {
        let root = self
            .installation
            .validate_data_root(&self.data_root)
            .map_err(|source| unsafe_model_path().with_source(source))?;
        for relative in [
            "butler.config.json",
            "auth",
            "auth/model-provider-credentials.json",
            "auth/credential-store.json",
            "auth/computer-key-homes.json",
        ] {
            let target = self
                .installation
                .validate_data_root(&self.data_root.join(relative))
                .map_err(|source| unsafe_model_path().with_source(source))?;
            if !target.starts_with(&root) {
                return Err(unsafe_model_path());
            }
        }
        Ok(root)
    }
}

pub(super) fn unsafe_model_path() -> GatewayApplicationError {
    GatewayApplicationError::Public {
        status: 409,
        code: "unsafe_configuration_path".into(),
        message: "Model configuration is outside the selected DATA directory.".into(),
        source: None,
    }
}
