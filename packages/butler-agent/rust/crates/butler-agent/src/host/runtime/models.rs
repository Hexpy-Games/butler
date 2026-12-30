//! One process model catalog/client; request snapshots remain request-owned.

use std::path::PathBuf;
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

use butler_core::configuration::ConfigurationWrites;
use butler_core::locale::LocaleCollation;
use butler_models::mcp_client::McpClient;
use butler_models::models::{
    ModelCatalog, ModelConfiguration, ModelConfigurationEnvironment, ModelProvider,
    ProviderObservation, ProviderObservationSink, provider_http_client,
};
use butler_runtime::operations::{PromptUsageMetrics, ProviderQuotaStore};
use butler_turn::btcc::{BtccError, OneShotRunner};

use crate::host::SystemIdentity;

pub(crate) struct ProcessModels {
    pub catalog: Arc<ModelCatalog>,
    pub configuration: Arc<ModelConfiguration>,
    pub provider: Arc<ModelProvider>,
    /// Latest subscription quota per provider, fed by the provider client.
    pub quota: Arc<ProviderQuotaStore>,
    /// Runs external programs for background rounds; the external loop ends their rests.
    pub one_shot: Arc<OneShotRunner>,
}

impl ProcessModels {
    pub(crate) async fn new_with_mcp(
        data_root: PathBuf,
        environment: ModelConfigurationEnvironment,
        writes: Arc<ConfigurationWrites>,
        collation: Arc<LocaleCollation>,
        mcp_client: Arc<McpClient>,
    ) -> Result<Self, BtccError> {
        tokio::task::spawn_blocking(move || {
            Self::new_with_visual_capability(
                data_root,
                environment,
                writes,
                collation,
                Some(Arc::new(crate::host::ZaiVisionCapability::new(mcp_client))),
            )
        })
        .await
        .map_err(|error| {
            BtccError::relayed("model_catalog_unavailable", error.to_string()).with_source(error)
        })?
    }

    fn new_with_visual_capability(
        data_root: PathBuf,
        environment: ModelConfigurationEnvironment,
        writes: Arc<ConfigurationWrites>,
        collation: Arc<LocaleCollation>,
        visual_capability: Option<Arc<dyn butler_models::models::ProviderVisualCapabilityPort>>,
    ) -> Result<Self, BtccError> {
        let client = provider_http_client().map_err(|error| {
            BtccError::relayed("provider_client_unavailable", error.to_string()).with_source(error)
        })?;
        let catalog = Arc::new(ModelCatalog::open(&data_root).map_err(|error| {
            BtccError::relayed("model_catalog_unavailable", error.to_string()).with_source(error)
        })?);
        let configuration = Arc::new(
            ModelConfiguration::new(
                data_root.clone(),
                environment,
                Arc::new(SystemIdentity),
                catalog.clone(),
                collation,
                client.clone(),
                writes,
            )
            .map_err(|error| {
                BtccError::relayed("model_configuration_unavailable", error.to_string())
                    .with_source(error)
            })?,
        );
        let quota = Arc::new(ProviderQuotaStore::open(
            &data_root,
            Arc::new(SystemIdentity),
        ));
        configuration.set_provider_quota_sink(quota.clone());
        let one_shot = Arc::new(OneShotRunner::new(&data_root));
        let provider = ModelProvider::new(
            client,
            configuration.clone(),
            Arc::new(ProviderCounts::default()),
            catalog.clone(),
            Arc::new(SystemIdentity),
            Arc::new(PromptUsageMetrics::new(data_root, Arc::new(SystemIdentity))),
        )
        .with_quota_sink(quota.clone())
        .with_one_shot(one_shot.clone());
        let provider = Arc::new(match visual_capability {
            Some(capability) => provider.with_visual_capability(capability),
            None => provider,
        });
        Ok(Self {
            catalog,
            configuration,
            provider,
            quota,
            one_shot,
        })
    }
}

/// The service's models after saved API keys still in plain text moved into
/// the credential store (#217); logs what happened (never a key). An entry
/// that cannot move keeps its key where it was; the move is retried at the
/// next start.
pub(crate) async fn with_moved_credentials(models: ProcessModels) -> ProcessModels {
    match models.configuration.migrate_provider_credentials().await {
        Ok(report) => {
            if let Some(line) = report.log_line() {
                eprintln!("{}", butler_core::diagnostics::timestamped(&line));
            }
        }
        Err(error) => butler_core::diagnostic!("[native-credentials] migration failed: {error}"),
    }
    let configuration = models.configuration.clone();
    tokio::spawn(async move {
        if let Err(error) = configuration.discover_missing_local_images().await {
            tracing::debug!(%error, "Local image startup discovery failed");
        }
    });
    models
}

/// Passive diagnostics retain counters only, never prompt text, auth or result bytes.
/// A failed request logs the provider's own (redacted, bounded) error text.
#[derive(Default)]
struct ProviderCounts {
    requests: AtomicU64,
    request_bytes: AtomicU64,
    responses: AtomicU64,
    failures: AtomicU64,
}

impl ProviderObservationSink for ProviderCounts {
    fn request(&self, observation: ProviderObservation) {
        self.requests.fetch_add(1, Ordering::Relaxed);
        self.request_bytes
            .fetch_add(observation.request_bytes as u64, Ordering::Relaxed);
    }
    fn response(&self, _: &str, _: &str) {
        self.responses.fetch_add(1, Ordering::Relaxed);
    }
    fn failure(&self, error: &butler_turn::btcc::ProviderRequestError) {
        self.failures.fetch_add(1, Ordering::Relaxed);
        butler_core::diagnostic!(
            "[provider] {} {} request failed: code={} status={} cause={}",
            error.provider,
            error.model.as_deref().unwrap_or("-"),
            error.code,
            error
                .status_code
                .map_or("-".into(), |status| status.to_string()),
            error.cause.as_deref().unwrap_or("-")
        );
    }
}
