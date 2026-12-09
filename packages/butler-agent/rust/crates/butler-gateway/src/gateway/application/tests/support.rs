mod message_files;
use crate::gateway::InputOrigin;
use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
};

use serde_json::{Value, json};

use super::super::*;
use crate::gateway::MessageSendRequest;
use butler_turn::btcc::ReasoningEffort;

mod personalization;
mod relocation;
pub(super) use relocation::UnprovidedRelocation;

pub(super) struct Clock(pub(super) AtomicU64);
pub(super) struct RuntimeInfo;

impl AppRuntimeInfoProvider for RuntimeInfo {
    fn app_version(&self) -> Result<String, GatewayApplicationError> {
        Ok("1.0.0".into())
    }
}

impl AppIdentityClock for Clock {
    fn new_uuid(&self) -> String {
        let n = self.0.fetch_add(1, Ordering::Relaxed);
        format!("00000000-0000-4000-8000-{n:012x}")
    }
    fn now_iso(&self) -> String {
        "2026-09-14T00:00:00.000Z".into()
    }
    fn iso_after_millis(&self, _: u64) -> String {
        "2026-09-14T00:01:00.000Z".into()
    }
}

pub(super) struct Admission;
pub(super) struct UnprovidedSessions;

pub(super) struct ModelCatalog;

impl AppModelCatalogPort for ModelCatalog {
    fn execute(
        &self,
        _: AppModelCatalogCommand,
        _: tokio_util::sync::CancellationToken,
    ) -> ApplicationFuture<Value> {
        Box::pin(async { Err(GatewayApplicationError::internal()) })
    }
}

pub(super) struct Personalization;

pub(super) struct SettingsMutation;

impl AppSettingsMutationPort for SettingsMutation {
    fn apply(&self, _: Value, _: Value) -> ApplicationFuture<()> {
        Box::pin(async { Ok(()) })
    }
}

impl AppContextReadPort for UnprovidedSessions {
    fn read(&self, _: AppContextReadQuery) -> ApplicationFuture<AppContextReadFacts> {
        Box::pin(async { Ok(test_context_facts()) })
    }
}

pub(super) fn test_context_facts() -> AppContextReadFacts {
    AppContextReadFacts {
        usage: None,
        compaction_summary: None,
        session_usage: None,
        auth_mode: butler_models::models::UsageAuthMode::Unknown,
        configuration: None,
        budget: AppContextBudgetFacts {
            context_window_tokens: 200_000,
            reserved_output_tokens: 8_000,
            reserved_tool_tokens: 8_000,
            compaction_prompt_reserve_tokens: 4_000,
            max_output_tokens: Some(8_000),
        },
    }
}

impl AppSessionWorkspaceProvisioner for UnprovidedSessions {
    fn provision(
        &self,
        _: AppSessionWorkspaceSnapshot,
        _: tokio_util::sync::CancellationToken,
    ) -> ApplicationFuture<()> {
        Box::pin(async { Err(GatewayApplicationError::internal()) })
    }
    fn branch_info(
        &self,
        _: AppSessionBranchQuery,
        _: tokio_util::sync::CancellationToken,
    ) -> ApplicationFuture<Value> {
        Box::pin(async {
            Ok(json!({
                "available": false,
                "workspace_mode": "none",
                "safe_status": "unavailable"
            }))
        })
    }
}

pub(super) struct UnprovidedBranchConversations;

impl crate::gateway::application::AppBranchConversationReader for UnprovidedBranchConversations {
    fn resolve_app_session(
        &self,
        _: String,
    ) -> crate::gateway::ApplicationFuture<Option<(String, String)>> {
        Box::pin(async { Ok(None) })
    }

    fn answer(
        &self,
        _: String,
    ) -> crate::gateway::ApplicationFuture<Option<crate::gateway::AppBranchCanonicalAnswer>> {
        Box::pin(async { Ok(None) })
    }

    fn context(&self, _: String, _: String) -> crate::gateway::ApplicationFuture<Option<String>> {
        Box::pin(async { Ok(None) })
    }
}

pub(super) struct TestBranchSummarizer;

impl crate::gateway::application::AppBranchSummarizer for TestBranchSummarizer {
    fn summarize(
        &self,
        _: crate::gateway::AppBranchSummaryInput,
        _: tokio_util::sync::CancellationToken,
    ) -> crate::gateway::ApplicationFuture<crate::gateway::AppBranchSummary> {
        Box::pin(async {
            Ok(crate::gateway::AppBranchSummary {
                text: "test summary".into(),
                excerpt_truncated: false,
            })
        })
    }
}

impl AppSessionWorkProgress for UnprovidedSessions {
    fn read(&self, _: String) -> ApplicationFuture<Option<AppWorkProgress>> {
        Box::pin(async { Err(GatewayApplicationError::internal()) })
    }
}

impl AppWorkStreamReader for UnprovidedSessions {
    fn list_active(&self, _: AppWorkStreamQuery) -> ApplicationFuture<Value> {
        Box::pin(async { Ok(json!([])) })
    }

    fn reconcile_turn(&self, _: AppWorkStreamTurnOutcome) -> ApplicationFuture<()> {
        Box::pin(async { Ok(()) })
    }
}

impl AppSubsessionPort for UnprovidedSessions {
    fn projection(&self, _: String, _: Option<AppSessionViewPage>) -> ApplicationFuture<Value> {
        Box::pin(async { Ok(json!({"steward_children":[],"workers":[]})) })
    }
    fn cancel(&self, _: String, _: String) -> ApplicationFuture<Value> {
        Box::pin(async { Err(GatewayApplicationError::internal()) })
    }
    fn resume(&self, _: String, _: String) -> ApplicationFuture<Value> {
        Box::pin(async { Err(GatewayApplicationError::internal()) })
    }
    fn read_operation_output_chunks(
        &self,
        _: String,
        _: String,
        _: String,
    ) -> ApplicationFuture<Vec<super::super::operation_output::OperationOutputChunk>> {
        Box::pin(async { Ok(Vec::new()) })
    }
}

pub(super) struct Authority;

impl AppAuthorityHandoff for Authority {
    fn session_requests(
        &self,
        _: String,
        _: Vec<String>,
    ) -> ApplicationFuture<(Vec<serde_json::Value>, Vec<serde_json::Value>)> {
        Box::pin(async { Ok((vec![], vec![])) })
    }

    fn close_self_session(&self, _: String, _: String) -> ApplicationFuture<()> {
        Box::pin(async { Ok(()) })
    }
    fn list_all_permissions(&self) -> ApplicationFuture<Vec<crate::gateway::AppGrantView>> {
        Box::pin(async { Ok(vec![]) })
    }
    fn revoke_permissions(&self, _: Vec<crate::gateway::AppGrantRef>) -> ApplicationFuture<()> {
        Box::pin(async { Ok(()) })
    }
    fn list(&self, _: String) -> ApplicationFuture<AppAuthorityPage> {
        Box::pin(async {
            Ok(AppAuthorityPage {
                requests: vec![],
                permissions: vec![],
            })
        })
    }
    fn revoke(&self, _: String, _: String) -> ApplicationFuture<()> {
        Box::pin(async { Ok(()) })
    }
    fn decide(&self, input: AppAuthorityDecisionInput) -> ApplicationFuture<AppAuthorityDecision> {
        Box::pin(async move {
            Ok(AppAuthorityDecision {
                request_ref: input.request_ref,
                decision: "allowed".into(),
                admitted: true,
                question_followup: None,
            })
        })
    }
    fn retry_decided(&self) -> ApplicationFuture<Vec<(String, String, String)>> {
        Box::pin(async { Ok(vec![]) })
    }
    fn settle_question_followup(&self, _: String) -> ApplicationFuture<()> {
        Box::pin(async { Ok(()) })
    }
}

impl AppAdmissionAuthority for Admission {
    fn read_ledger_source(
        &self,
        _: AppLedgerSourceRequest,
    ) -> ApplicationFuture<AppSourceDocument> {
        Box::pin(async { Err(GatewayApplicationError::internal()) })
    }
    fn snapshot_source(
        &self,
        _: AppSourceSnapshotRequest,
    ) -> ApplicationFuture<MaterializedResponderFile> {
        Box::pin(async { Err(GatewayApplicationError::internal()) })
    }
    fn admit_visual(&self, request: VisualAdmissionRequest) -> ApplicationFuture<Value> {
        Box::pin(async move {
            Ok(Value::Array(
                request
                    .files
                    .into_iter()
                    .map(|file| Value::String(file.id))
                    .collect(),
            ))
        })
    }
}

pub(super) struct Native(pub(super) Mutex<Vec<AppTurn>>);

impl AppNativeIngress for Native {
    fn enqueue(&self, turn: AppTurn) -> ApplicationFuture<EnqueueReceipt> {
        self.0.lock().unwrap().push(turn);
        Box::pin(async {
            Ok(EnqueueReceipt {
                queue_id: "app:m1".into(),
            })
        })
    }
    fn find(&self, _: AppTurn) -> ApplicationFuture<Option<EnqueueReceipt>> {
        Box::pin(async { Ok(None) })
    }
    fn enqueue_cancel(&self, _: AppCancellation) -> ApplicationFuture<EnqueueReceipt> {
        Box::pin(async {
            Ok(EnqueueReceipt {
                queue_id: "app:cancel-1".into(),
            })
        })
    }
    fn stop_confirmed(&self, _: String) -> ApplicationFuture<bool> {
        Box::pin(async { Ok(false) })
    }
}

pub(super) struct Assets;

impl AppNativeAssetResolver for Assets {
    fn resolve(&self, _: ClaimedNativeSnapshot) -> ApplicationFuture<ResolvedNativeAssets> {
        Box::pin(async {
            Ok(ResolvedNativeAssets {
                attachments: json!([]),
                image_admission: None,
                session_references: json!([]),
            })
        })
    }
}

pub(super) struct Ready;

impl AppExecutorReadiness for Ready {
    fn readiness(&self) -> Result<RuntimeReadinessView, GatewayApplicationError> {
        Ok(RuntimeReadinessView {
            authenticated_gateway_ready: true,
            btcc_executor_ready: true,
            executor_pid: Some(1),
            executor_ready_at: Some("now".into()),
            raw_text_included: false,
        })
    }
}

pub(super) struct Materializer;

impl AppArtifactMaterializer for Materializer {
    fn materialize(
        &self,
        _: ArtifactMaterializationRequest,
    ) -> ApplicationFuture<Vec<MaterializedResponderFile>> {
        Box::pin(async { Ok(Vec::new()) })
    }
}

pub(super) struct SettingsFacts;

impl AppSettingsFactsProvider for SettingsFacts {
    fn refresh(&self) -> ApplicationFuture<()> {
        Box::pin(async { Ok(()) })
    }

    fn snapshot(&self) -> Result<Arc<AppSettingsFacts>, GatewayApplicationError> {
        let model = AppModelMetadata {
            provider_id: "openai".into(),
            provider_family_id: None,
            model_id: "gpt-test".into(),
            model_ref: "openai/gpt-test".into(),
            context_window_tokens: Some(200_000),
            aliases: Arc::from([]),
            runtime_supported: true,
            registered: true,
            enabled: true,
            reasoning_efforts: Arc::from([ReasoningEffort::Medium]),
            default_reasoning_effort: ReasoningEffort::Medium,
        };
        Ok(Arc::new(AppSettingsFacts {
            registered_models: Arc::from([model.clone()]),
            known_models: Arc::from([model]),
            config_default_model: Some("openai/gpt-test".into()),
            config_model_fallback: AppModelFallbackFacts::default(),
            catalog_generation: "catalog-1".into(),
            native_settings: serde_json::json!({}),
            routine_presets: Arc::from([]),
        }))
    }
}

pub(super) struct Claims;

impl AppApprovalClaims for Claims {
    fn retains_claim(&self, _: String) -> ApplicationFuture<bool> {
        Box::pin(async { Ok(false) })
    }
}

pub(super) struct Liveness;

pub(super) struct UnprovidedMonitoring;

impl AppMonitoringPort for UnprovidedMonitoring {
    fn work_status(&self) -> ApplicationFuture<Vec<AppBoundWorkStatusFact>> {
        Box::pin(async { Err(GatewayApplicationError::internal()) })
    }
    fn usage_monitor(
        &self,
        _: AppUsageMonitorQuery,
    ) -> ApplicationFuture<crate::gateway::AppUsageMonitorView> {
        Box::pin(async { Err(GatewayApplicationError::internal()) })
    }
    fn system_events(&self, _: AppMonitorPage) -> ApplicationFuture<Value> {
        Box::pin(async { Err(GatewayApplicationError::internal()) })
    }
}

impl AppQueueOwnerLiveness for Liveness {
    fn definitely_dead(&self, _: &str, _: &str) -> bool {
        false
    }
}

pub(super) fn dependencies(native: Arc<Native>, clock: u64) -> AppApplicationDependencies {
    AppApplicationDependencies {
        canon: Arc::new(crate::gateway::UnavailableCanon),
        data_reset: None,
        plugins: None,
        hooks: None,
        service_shutdown: tokio_util::sync::CancellationToken::new(),
        updates: test_updates(),
        skills: test_skills(),
        mcp_client: Arc::new(butler_models::mcp_client::McpClient::new(
            std::env::temp_dir().join(format!("butler-test-mcp-{}", uuid::Uuid::new_v4())),
            Default::default(),
        )),
        native_ingress: native,
        native_assets: Arc::new(Assets),
        executor_readiness: Arc::new(Ready),
        admission: Arc::new(Admission),
        artifact_materializer: Arc::new(Materializer),
        message_files: Arc::new(Materializer),
        settings_facts: Arc::new(SettingsFacts),
        settings_mutations: Arc::new(SettingsMutation),
        runtime_info: Arc::new(RuntimeInfo),
        model_catalog: Arc::new(ModelCatalog),
        personalization: Arc::new(Personalization),
        new_chat_briefing: Arc::new(crate::gateway::TestNewChatBriefing),
        memory_management: Arc::new(Personalization),
        monitoring: Arc::new(UnprovidedMonitoring),
        project_dashboard_ledger: Arc::new(crate::gateway::TestProjectDashboardLedger),
        plan_decision_ledger: Arc::new(TestAppPlanDecisionLedger),
        project_dashboard_briefing: Arc::new(crate::gateway::TestProjectDashboardBriefing),
        relocation_host: Arc::new(UnprovidedRelocation),
        context_read: Arc::new(UnprovidedSessions),
        identity_clock: Arc::new(Clock(AtomicU64::new(clock))),
        approval_claims: Arc::new(Claims),
        queue_owner_liveness: Arc::new(Liveness),
        authority_handoff: Arc::new(Authority),
        session_workspaces: Arc::new(UnprovidedSessions),
        session_work_progress: Arc::new(UnprovidedSessions),
        work_streams: Arc::new(UnprovidedSessions),
        subsessions: Arc::new(UnprovidedSessions),
        external_turns: Arc::new(UnavailableExternalTurns),
        branch_conversations: Arc::new(UnprovidedBranchConversations),
        session_title_generator: Arc::new(TestBranchSummarizer),
        session_topic_classifier: Arc::new(super::super::smart_groups::NoTopicClassifier),
        branch_summarizer: Arc::new(TestBranchSummarizer),
        setup: crate::gateway::application::test_setup_port(),
    }
}

pub(super) fn test_updates() -> Arc<butler_runtime::operations::AppUpdateService> {
    let root = std::env::temp_dir().join(format!("butler-update-test-{}", uuid::Uuid::new_v4()));
    Arc::new(
        butler_runtime::operations::AppUpdateService::new(
            root.join("data"),
            root.join("installation"),
            Some("1.0.0".into()),
            false,
        )
        .unwrap(),
    )
}

pub(super) fn test_skills() -> Arc<butler_runtime::skills::Skills> {
    let root = std::env::temp_dir().join(format!("butler-test-skills-{}", uuid::Uuid::new_v4()));
    Arc::new(butler_runtime::skills::Skills::new(root.clone(), root))
}

pub(super) fn command(client: &str, text: &str) -> SendMessageCommand {
    SendMessageCommand {
        origin: InputOrigin::User,
        chat_id: "general".into(),
        request: MessageSendRequest {
            image_edit: None,
            expected_project_id: None,
            content_parts: None,
            chat_id: Some(json!("general")),
            text: Some(json!(text)),
            client_message_id: Some(json!(client)),
            attachments: None,
            model: None,
            reasoning_effort: None,
            access_mode: None,
            plan_mode: None,
            subsession_result: None,
            schedule_run: None,
        },
    }
}

pub(super) fn temp_path(label: &str) -> PathBuf {
    std::env::temp_dir().join(format!(
        "butler-h1b-{label}-{}-{}.sqlite",
        std::process::id(),
        uuid::Uuid::new_v4()
    ))
}

impl crate::gateway::AppSessionTitleGenerator for TestBranchSummarizer {
    fn generate(
        &self,
        _input: crate::gateway::AppSessionTitleInput,
        _cancellation: tokio_util::sync::CancellationToken,
    ) -> crate::gateway::ApplicationFuture<String> {
        Box::pin(async { Ok("Generated chat title".into()) })
    }
}
