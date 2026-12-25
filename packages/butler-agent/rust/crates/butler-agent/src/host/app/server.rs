//! One process-owned App HTTP listener and its App-only artifact file owner.
use crate::host::AppSubsessions;

mod composition;
mod security_store;
mod startup;
mod tunnel_port;

use std::net::SocketAddr;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use tokio::net::TcpListener;

use butler_gateway::gateway::{
    AppApplication, AppApplicationConfig, AppApplicationDependencies, AppIdentityClock,
    AppMessageFiles, GatewayApplicationError, GatewayConfig, GatewayServer, InProcessGateway,
    InboundQueue, LocalAuthConfig,
};
use butler_runtime::operations::ServiceReadiness;
use butler_turn::btcc::BtccError;

use crate::host::app::dashboard::AppDashboardLedger;
use crate::host::app::dashboard_briefing::AppDashboardBriefing;
use crate::host::app::new_chat_briefing::AppNewChatBriefing;
use crate::host::app::plan_decision::AppPlanDecisionLedger;
use crate::host::app::runtime_ports::{
    AppMemoryManagement, AppRuntimeInfo, AppSessionTitleGeneratorAdapter,
    AppSessionTopicClassifierAdapter,
};
use crate::host::app::runtime_ports::{AppSetup, AppSetupParts, ButlerAccount, ComputerMemory};
use crate::host::canon_online::CanonOnline;
use crate::host::service::configuration::AppServiceConfiguration;
use crate::host::{
    ActiveAppEndpoint, AgentRuntime, AppAdmission, AppApprovalClaimsAdapter, AppAssets,
    AppBranchConversations, AppBranchSummarizerAdapter, AppContextRead, AppIngress,
    AppModelCatalog, AppMonitoring, AppQueueOwnerLivenessAdapter, AppReadiness, AppSessionProgress,
    AppSessionWorkspaces, AppSettingsFactsAdapter, AppSettingsMutation, AuthorityHandoff,
    ResolvedInstallation, SystemIdentity,
};
use security_store::AppSecurityStore;
#[cfg(feature = "e2e-fixtures")]
mod startup_hold;

pub(crate) struct AppServer {
    listener: Option<GatewayServer>,
    /// Bound address, kept after the listener stops.
    address: Option<SocketAddr>,
    listener_ready: Arc<AtomicBool>,
    pub(super) application: Arc<AppApplication>,
    artifacts: Arc<AppMessageFiles>,
    setup: AppSetup,
}

/// What the process owns and hands every App server it starts.
pub(crate) struct AppServerOwners {
    pub(crate) endpoint: Arc<ActiveAppEndpoint>,
    pub(crate) queue: Arc<InboundQueue>,
    pub(crate) writer: Arc<butler_gateway::gateway::TranscriptWriter>,
    pub(crate) receipt: Arc<ServiceReadiness>,
    /// The process's token, shared with its other gateway clients, so a
    /// rotated connection code reaches all of them.
    pub(crate) local_auth: LocalAuthConfig,
}

impl AppServer {
    pub(crate) async fn effective_default_model(&self) -> Result<String, BtccError> {
        use butler_gateway::gateway::GatewayApplication;
        let settings =
            self.application.read_settings().await.map_err(|error| {
                BtccError::relayed("default_model_unavailable", error.to_string())
            })?;
        settings["model"]
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| {
                BtccError::relayed("default_model_unavailable", "Settings has no default model")
            })
    }

    pub(crate) fn local_addr(&self) -> Option<SocketAddr> {
        self.address
    }

    pub(crate) fn in_process(&self) -> Option<InProcessGateway> {
        self.listener.as_ref().map(GatewayServer::in_process)
    }

    /// Reserve the address before any startup persistence or runtime DB opens.
    pub(crate) async fn bind(
        config: &AppServiceConfiguration,
        port: u16,
    ) -> Result<Option<TcpListener>, BtccError> {
        if config.remote_socket().is_some() {
            return Ok(None);
        }
        let host = &config.host;
        TcpListener::bind((host.as_str(), port))
            .await
            .map(Some)
            .map_err(|error| {
                BtccError::relayed(
                    "app_listener_bind_failed",
                    format!("{host}:{port}: {error}"),
                )
            })
    }

    pub(crate) async fn open(
        runtime: &AgentRuntime,
        data_root: &std::path::Path,
        installation: &ResolvedInstallation,
        app_config: &AppServiceConfiguration,
        owners: AppServerOwners,
        listener: Option<TcpListener>,
    ) -> Result<Self, BtccError> {
        app_config.validate()?;
        let artifacts = Arc::new(AppMessageFiles::new(
            data_root,
            super::schedule_clock::clock(),
        ));
        let result = Self::open_with_artifacts(
            runtime,
            data_root,
            installation,
            app_config,
            owners,
            artifacts.clone(),
            listener,
        )
        .await;
        if result.is_err() {
            let _ = artifacts.close().await;
        }
        result
    }

    async fn open_with_artifacts(
        runtime: &AgentRuntime,
        data_root: &std::path::Path,
        installation: &ResolvedInstallation,
        app_config: &AppServiceConfiguration,
        owners: AppServerOwners,
        artifacts: Arc<AppMessageFiles>,
        listener: Option<TcpListener>,
    ) -> Result<Self, BtccError> {
        let listener_ready = Arc::new(AtomicBool::new(false));
        let settings =
            Arc::new(open_settings(runtime, data_root, listener.as_ref(), installation).await?);
        let account = app_config
            .butler_account_enabled()
            .then(|| ButlerAccount::new(data_root).map(Arc::new))
            .transpose()?;
        let tunnel_account = account.clone();
        let setup = owners
            .start_setup(runtime, settings.clone(), installation, data_root, account)
            .await?;
        let dependencies = composition::dependencies(
            composition::Context {
                runtime,
                data_root,
                installation,
            },
            &owners,
            artifacts.clone(),
            settings,
            setup.clone(),
            listener_ready.clone(),
        )
        .await?;
        let application = open_application(app_config, data_root, dependencies, &owners).await?;
        use butler_core::plugins::PluginPort;
        crate::host::plugins::Admin(runtime.plugins.clone())
            .bind_connector_store(application.connector_store());
        let memory_application = Arc::downgrade(&application);
        runtime
            .daily_cognition
            .gate
            .set_sink(Arc::new(move |payload| {
                let application = memory_application.upgrade();
                Box::pin(async move {
                    if let Some(application) = application {
                        application.memory_event_sink()(payload).await?;
                    }
                    Ok(())
                })
            }));
        let draft_application = Arc::downgrade(&application);
        runtime.answer_drafts.set_sink(Arc::new(move |payload| {
            if let Some(application) = draft_application.upgrade() {
                application.publish_answer_draft(payload);
            }
        }));
        let thinking_application = Arc::downgrade(&application);
        runtime.thinking.set_sink(Arc::new(move |payload| {
            if let Some(application) = thinking_application.upgrade() {
                application.publish_thinking(payload);
            }
        }));
        Self::activate_listener(
            listener,
            application,
            gateway_config(
                app_config,
                data_root,
                installation,
                owners.local_auth,
                tunnel_account,
                owners.endpoint.background_commands(),
            ),
            setup,
            listener_ready,
            artifacts,
            data_root,
        )
        .await
    }

    async fn activate_listener(
        listener: Option<TcpListener>,
        application: Arc<AppApplication>,
        gateway_config: GatewayConfig,
        setup: AppSetup,
        listener_ready: Arc<AtomicBool>,
        artifacts: Arc<AppMessageFiles>,
        data_root: &std::path::Path,
    ) -> Result<Self, BtccError> {
        // Waking background commands keep their events in this App.
        let background_commands = &gateway_config.background_commands;
        background_commands.attach_wakes(application.clone()).await;
        let server = startup::activate(
            listener,
            application.clone(),
            gateway_config,
            &setup,
            &listener_ready,
            data_root,
        )
        .await?;
        Ok(Self {
            address: server.local_addr(),
            listener: Some(server),
            listener_ready,
            application,
            artifacts,
            setup,
        })
    }

    pub(crate) async fn stop_accepting(&self) -> Result<(), BtccError> {
        if let Some(listener) = &self.listener {
            listener.stop_accepting();
        }
        let queue = self
            .application
            .stop_queue_dispatch()
            .await
            .map_err(app_error);
        self.listener_ready.store(false, Ordering::Release);
        queue
    }

    /// Stop HTTP admission before the process drains its native inbound queue.
    pub(crate) async fn stop_listener(&mut self) -> Result<(), BtccError> {
        let queue = self.stop_accepting().await;
        self.listener_ready.store(false, Ordering::Release);
        self.application.cancel_updates();
        let listener = match self.listener.take() {
            Some(server) => server.close().await.map_err(|error| {
                BtccError::relayed("app_listener_close_failed", error.to_string())
                    .with_source(error)
            }),
            None => Ok(()),
        };
        let projection = self.application.drain_projection().await.map_err(app_error);
        let dispatch = self.application.stop_dispatch().await.map_err(app_error);
        queue.and(listener).and(projection).and(dispatch)
    }

    /// Drain the App projection and its file jobs before native runtime owners.
    pub(crate) async fn close_application(&mut self) -> Result<(), BtccError> {
        let listener =
            crate::host::service::shutdown_trace::measure("app_admission", self.stop_listener())
                .await;
        crate::host::service::shutdown_trace::measure("app_setup_join", self.setup.close()).await;
        let application = self.application.close().await.map_err(app_error);
        let artifacts = crate::host::service::shutdown_trace::measure(
            "app_artifacts_join",
            self.artifacts.close(),
        )
        .await
        .map_err(app_error);
        listener.and(application).and(artifacts)
    }
}

async fn open_application(
    config: &AppServiceConfiguration,
    data_root: &std::path::Path,
    dependencies: AppApplicationDependencies,
    owners: &AppServerOwners,
) -> Result<Arc<AppApplication>, BtccError> {
    let application = Arc::new(
        AppApplication::open(
            AppApplicationConfig {
                database_path: config.db_path.clone(),
                butler_data: data_root.to_path_buf(),
                folder_selection_secret: config.folder_selection_secret.clone(),
            },
            dependencies,
        )
        .await
        .map_err(app_error)?,
    );
    owners
        .writer
        .observe_appends(application.transcript_append_listener());
    owners
        .queue
        .observe_settlements(application.inbound_settlement_listener());
    owners
        .queue
        .observe_settlements(application.stop_settlement_listener());
    application.observe_hook_blocks();
    application.start_push();
    Ok(application)
}

impl Drop for AppServer {
    fn drop(&mut self) {
        self.listener_ready.store(false, Ordering::Release);
    }
}

/// The listener configuration: the captured settings with the process's
/// token, the bundled UI and the Settings → Security store.
fn gateway_config(
    app_config: &AppServiceConfiguration,
    data_root: &std::path::Path,
    installation: &ResolvedInstallation,
    local_auth: LocalAuthConfig,
    butler_account: Option<Arc<ButlerAccount>>,
    background_commands: Arc<butler_runtime::background_commands::BackgroundCommands>,
) -> GatewayConfig {
    let mut config = app_config.gateway_config();
    config.background_commands = background_commands;
    config.local_auth = local_auth;
    config.output_data = Some(data_root.to_path_buf());
    config.favicon_cache_root = Some(data_root.join(butler_platform::data_paths::FAVICONS));
    config.static_ui_root = Some(installation.resources().join("app-client/dist"));
    config.security_store = Some(Arc::new(AppSecurityStore::new(
        data_root.to_path_buf(),
        installation.clone(),
    )));
    if let Some(account) = butler_account {
        config.tunnel = Some(Arc::new(tunnel_port::AppTunnelPort {
            account,
            data_root: data_root.to_path_buf(),
        }));
    }
    config
}

async fn open_settings(
    runtime: &AgentRuntime,
    data_root: &std::path::Path,
    listener: Option<&TcpListener>,
    installation: &ResolvedInstallation,
) -> Result<AppSettingsFactsAdapter, BtccError> {
    let address = listener
        .map(TcpListener::local_addr)
        .transpose()
        .map_err(|error| BtccError::relayed("app_listener_address_failed", error.to_string()))?;
    AppSettingsFactsAdapter::open(
        runtime.models.configuration.clone(),
        runtime.profile.clone(),
        data_root.to_path_buf(),
        address.map(|address| format!("http://{address}")),
        "local".into(),
        installation.app_version(),
    )
    .await
    .map_err(app_error)
}

fn open_updates(
    data_root: &std::path::Path,
    installation: &ResolvedInstallation,
) -> Result<butler_runtime::operations::AppUpdateService, BtccError> {
    crate::host::cli::update::open_app_update(data_root, installation)
        .map_err(|code| BtccError::relayed(code.to_string(), "App update service is unavailable"))
}

/// Keeps the gateway's underlying error as the source, so the service log
/// names the root cause (`[native-service] cause=...`).
fn app_error(error: GatewayApplicationError) -> BtccError {
    let (code, message, source) = match error {
        GatewayApplicationError::Public {
            code,
            message,
            source,
            ..
        } => (code.into(), message, source),
        GatewayApplicationError::Internal { source } => (
            "app_application_failed".into(),
            "App application is unavailable".to_owned(),
            source,
        ),
    };
    BtccError::Relayed {
        code,
        message,
        source,
    }
}

async fn start_application(
    application: &butler_gateway::gateway::AppApplication,
) -> Result<(), butler_gateway::gateway::GatewayApplicationError> {
    // Interruption transcripts precede FIFO lease recovery, so their exact
    // old claims remain valid until terminal projection settles them.
    application.drain_projection().await?;
    application.start_dispatch().await
}

impl AppServerOwners {
    async fn start_setup(
        &self,
        runtime: &AgentRuntime,
        settings: Arc<AppSettingsFactsAdapter>,
        installation: &ResolvedInstallation,
        data_root: &std::path::Path,
        butler_account: Option<Arc<ButlerAccount>>,
    ) -> Result<AppSetup, BtccError> {
        let butler_backup = if let Some(account) = &butler_account {
            Some(
                crate::host::backup::BackupService::start(data_root, installation, account.clone())
                    .await?,
            )
        } else {
            None
        };
        let canon_online = butler_account.as_ref().map(|account| {
            let online = CanonOnline::start(
                account.clone(),
                runtime.canon.storage(),
                runtime.service_shutdown.clone(),
            );
            runtime.canon.attach_online(online.clone());
            online
        });
        Ok(AppSetup::start(AppSetupParts {
            computer_memory: Arc::new(ComputerMemory {
                data: data_root.to_path_buf(),
                conversations: runtime.conversations.clone(),
                observer: runtime.conversation_observer.clone(),
                rules: runtime.memory_writes.clone(),
                profile: runtime.profile.clone(),
                reads: runtime.memory_reads.clone(),
                subsessions: runtime.subsessions.clone(),
            }),
            butler_account,
            canon_online,
            butler_backup,
            plugins: runtime.plugins.clone(),
            configuration: runtime.models.configuration.clone(),
            settings,
            installation: installation.clone(),
            data_root: data_root.to_path_buf(),
            executor: self.receipt.clone(),
            acquisition: runtime.memory_acquisition.clone(),
        }))
    }
}

fn native_assets(runtime: &AgentRuntime, data_root: &std::path::Path) -> Arc<AppAssets> {
    Arc::new(AppAssets::new(
        runtime.conversations.clone(),
        runtime.image_files.clone(),
        runtime.models.configuration.clone(),
        runtime.mcp_client.clone(),
        data_root,
    ))
}
