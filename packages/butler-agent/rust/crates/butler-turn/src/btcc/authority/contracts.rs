pub(in crate::btcc) mod folder_offer;
mod permission_projection;
pub(crate) use permission_projection::{PermissionSource, PermissionTarget};
use std::borrow::Cow;
use std::sync::Arc;

use serde_json::Value;

use crate::btcc::storage::BtccStorage;
use crate::btcc::{AccessMode, BtccSource, ScheduleRunContext};
use butler_core::locale::LocaleCollation;

/// Failures of authority requests (permission, schedule and modify decisions).
///
/// `Display` renders `code: message`; for policy refusals the message is the code.
#[derive(Clone, Debug, thiserror::Error)]
pub enum AuthorityError {
    /// A policy check refused or could not match the request (not found,
    /// corrupt record, identity mismatch, conflicting decision).
    #[error("{code}: {code}")]
    Policy {
        code: Cow<'static, str>,
        #[source]
        source: Option<BtccSource>,
    },
    /// Reading or writing authority records failed in storage.
    #[error("{code}: {message}")]
    Storage {
        code: Cow<'static, str>,
        message: String,
        #[source]
        source: Option<BtccSource>,
    },
}

impl AuthorityError {
    pub(crate) fn policy(code: impl Into<Cow<'static, str>>) -> Self {
        Self::Policy {
            code: code.into(),
            source: None,
        }
    }

    pub(crate) fn storage(code: impl Into<Cow<'static, str>>, message: impl Into<String>) -> Self {
        Self::Storage {
            code: code.into(),
            message: message.into(),
            source: None,
        }
    }

    /// Records `source` as the cause when none is recorded yet.
    #[must_use]
    pub(crate) fn with_source(self, cause: impl std::error::Error + Send + Sync + 'static) -> Self {
        match self {
            Self::Policy { code, source: None } => Self::Policy {
                code,
                source: Some(Arc::new(cause)),
            },
            Self::Storage {
                code,
                message,
                source: None,
            } => Self::Storage {
                code,
                message,
                source: Some(Arc::new(cause)),
            },
            other => other,
        }
    }

    /// The wire code.
    pub fn code(&self) -> &str {
        match self {
            Self::Policy { code, .. } | Self::Storage { code, .. } => code,
        }
    }

    pub(crate) fn message(&self) -> &str {
        match self {
            Self::Policy { code, .. } => code,
            Self::Storage { message, .. } => message,
        }
    }
}

/// Wire equality: the same code and message (causes are diagnostic only).
impl PartialEq for AuthorityError {
    fn eq(&self, other: &Self) -> bool {
        self.code() == other.code() && self.message() == other.message()
    }
}

impl Eq for AuthorityError {}

impl From<crate::btcc::StorageError> for AuthorityError {
    fn from(error: crate::btcc::StorageError) -> Self {
        Self::Storage {
            code: error.code().into(),
            message: error.message(),
            source: Some(Arc::new(error)),
        }
    }
}
pub(crate) type AuthorityResult<T> = Result<T, AuthorityError>;

/// A reviewed operation that needs the user's authority.
#[derive(Clone, Debug)]
pub struct AuthorityAdmissionInput {
    pub public_action_title: Option<String>,
    pub owner_session_id: String,
    pub source_session_id: String,
    pub source_turn_id: String,
    pub operation_occurrence_id: Option<String>,
    pub source_work_id: String,
    pub workspace_path: String,
    pub plan_revision_id: String,
    pub action_key: String,
    pub authority_generation: i64,
    pub capability: String,
    pub target: String,
    pub model_ref: String,
    pub reasoning_effort: String,
    pub category: Option<String>,
    // Passthrough: tool arguments/results/schemas, shaped by each tool.
    pub normalized_input: Value,
    pub folder_offer: Option<folder_offer::FolderOffer>,
    /// False after external content (D5): a standing permission no longer admits it.
    pub honor_standing_permission: bool,
    /// Nobody can answer (D8): report `Unattended` instead of storing a wait.
    pub unattended: bool,
}

/// Whether an operation may run, waits for the user, or was answered.
#[derive(Clone, Debug, PartialEq)]
pub enum AuthorityAdmissionResult {
    Granted,
    Pending {
        request_ref: String,
        projection: Box<AuthorityRequestProjection>,
    },
    Allowed {
        request_ref: String,
        source_work_id: String,
        normalized_target: String,
        // Passthrough: tool arguments/results/schemas, shaped by each tool.
        normalized_input: Value,
    },
    Denied {
        request_ref: String,
        denial_text: &'static str,
    },
    Modified {
        request_ref: String,
    },
    /// It would wait for the user, but the turn is unattended; nothing was stored.
    Unattended,
}

/// The user's answer to an authority request (`allow`, `deny` or `modify`).
#[derive(Clone, Debug)]
pub struct AuthorityDecisionInput {
    pub owner_session_id: String,
    pub request_ref: String,
    pub source_session_id: Option<String>,
    pub action: String,
    pub allow_scope: Option<String>,
    pub alternative_input: Option<String>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AuthorityDecisionResult {
    pub request_ref: String,
    pub owner_session_id: String,
    pub(crate) source_turn_id: String,
    pub(crate) source_work_id: String,
    pub(crate) schedule_client_message_id: String,
    pub(crate) schedule_input_text: String,
    pub(crate) model_ref: String,
    pub(crate) reasoning_effort: String,
    pub decision: RequestDecision,
    pub question_followup: Option<String>,
}
/// Claims execution of an allowed request.
#[derive(Clone, Debug)]
pub struct AuthorityExecutionInput {
    pub owner_session_id: String,
    pub request_ref: String,
    pub source_session_id: Option<String>,
    pub client_message_id: Option<String>,
    pub turn_id: String,
}
#[derive(Clone, Debug, PartialEq)]
pub struct AuthorityStoredExecution {
    pub(crate) request_ref: String,
    pub(crate) source_session_id: String,
    pub(crate) source_turn_id: String,
    pub source_call_id: Option<String>,
    pub source_work_id: String,
    pub workspace_path: String,
    pub plan_revision_id: String,
    pub action_key: String,
    pub(crate) authority_generation: i64,
    pub capability: String,
    pub normalized_target: String,
    pub(crate) category: String,
    // Passthrough: tool arguments/results/schemas, shaped by each tool.
    pub normalized_input: Value,
    pub decision: RequestDecision,
    pub allow_scope: String,
    pub(crate) alternative_input: Option<String>,
    pub outcome: RequestOutcome,
    // Passthrough: tool/effect receipts, shaped by the capability.
    pub(crate) outcome_receipt: Option<Value>,
}
/// The outcome of an allowed operation.
#[derive(Clone, Debug)]
pub struct AuthorityOutcomeInput {
    pub request_ref: String,
    pub owner_session_id: String,
    pub source_work_id: String,
    pub status: String,
    // Passthrough: tool/effect receipts, shaped by the capability.
    pub receipt: Option<Value>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AuthorityOperationalCloseResult {
    pub(crate) scope: &'static str,
    pub(crate) reason: String,
    pub(crate) closed_count: usize,
}
#[derive(Clone, Debug, PartialEq)]
pub struct AuthorityResumeSource {
    pub session_id: String,
    pub turn_id: String,
    pub original_event_id: String,
    pub original_message_id: String,
    pub original_message: String,
    pub destination: Option<crate::btcc::ProgressDestination>,
}

/// The public projection of a pending authority request (shown to the user
/// and to the model).
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct AuthorityRequestProjection {
    pub request_ref: String,
    pub category: String,
    pub reason: String,
    pub executable: String,
    pub command_count: u32,
    /// Display text of the permission "Allow for this conversation" would
    /// grant. Kept for the App's approval card until it renders `approval`.
    pub scope: AuthorityScopeProjection,
    pub source_turn_id: String,
    pub source_session_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_call_id: Option<String>,
    /// What the request would do, as data the App phrases in the user's
    /// language (#235).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approval: Option<super::approval::AuthorityApproval>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub questions: Option<Box<super::questions::UserQuestions>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub question_state: Option<String>,
}

/// The title and description of the permission a request would grant.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct AuthorityScopeProjection {
    pub title: String,
    pub description: String,
}
#[derive(Clone, Debug)]
pub(crate) struct AuthorityRecord {
    pub(crate) reusable: bool,
    pub(crate) request_id: String,
    pub(crate) request_ref: String,
    pub(crate) identity_sha256: String,
    pub(crate) owner_session_id: String,
    pub(crate) source_session_id: String,
    pub(crate) source_turn_id: String,
    pub(crate) source_call_id: Option<String>,
    pub(crate) source_work_id: String,
    pub(crate) workspace_path: String,
    pub(crate) plan_revision_id: String,
    pub(crate) action_key: String,
    pub(crate) authority_generation: i64,
    pub(crate) capability: String,
    pub(crate) normalized_target: String,
    pub(crate) normalized_input_json: String,
    pub(crate) folder_offer: Option<folder_offer::FolderOffer>,
    pub(crate) model_ref: String,
    pub(crate) reasoning_effort: String,
    pub(crate) category: String,
    pub(crate) reason: String,
    pub(crate) executable: String,
    pub(crate) command_count: i64,
    pub(crate) decision: RequestDecision,
    pub(crate) allow_scope: String,
    pub(crate) schedule_client_message_id: String,
    pub(crate) schedule_input_text: String,
    pub(crate) private_alternative_input: Option<String>,
    pub(crate) outcome: RequestOutcome,
    pub(crate) outcome_receipt_json: Option<String>,
    pub(crate) close_reason: Option<String>,
    pub(crate) close_scope: Option<String>,
    pub(crate) closed_at: Option<String>,
    pub(crate) created_at: String,
    pub(crate) updated_at: String,
}

#[derive(Clone, Debug)]
pub struct ConversationPermission {
    pub capability: String,
    pub target: String,
    pub cwd: Option<String>,
    pub grant_ref: String,
    pub owner_session_id: String,
    pub workspace_path: String,
    pub(crate) scope_key: String,
    pub title: String,
    pub description: String,
    pub created_at: String,
}
/// The stored decision of an authority request (`btcc_authority_requests.decision`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RequestDecision {
    Pending,
    Allowed,
    Denied,
    Modified,
}

impl RequestDecision {
    /// The stored decision text.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Allowed => "allowed",
            Self::Denied => "denied",
            Self::Modified => "modified",
        }
    }

    /// The decision of stored text (the column's CHECK admits only these).
    pub(crate) fn parse(value: &str) -> Option<Self> {
        match value {
            "pending" => Some(Self::Pending),
            "allowed" => Some(Self::Allowed),
            "denied" => Some(Self::Denied),
            "modified" => Some(Self::Modified),
            _ => None,
        }
    }
}

/// The stored outcome of an allowed request (`btcc_authority_requests.outcome`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RequestOutcome {
    Pending,
    Applied,
    Failed,
    Uncertain,
}

impl RequestOutcome {
    /// The stored outcome text.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Applied => "applied",
            Self::Failed => "failed",
            Self::Uncertain => "uncertain",
        }
    }

    /// The outcome of stored text (the column's CHECK admits only these).
    pub(crate) fn parse(value: &str) -> Option<Self> {
        match value {
            "pending" => Some(Self::Pending),
            "applied" => Some(Self::Applied),
            "failed" => Some(Self::Failed),
            "uncertain" => Some(Self::Uncertain),
            _ => None,
        }
    }
}

/// The user's answer to an authority request as received (`allow`, `deny`,
/// `modify`). Any other answer is recorded like a modification without an
/// alternative, as the source does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AuthorityAction {
    Allow,
    Deny,
    Modify,
    Unrecognized,
}

impl AuthorityAction {
    pub(crate) fn parse(action: &str) -> Self {
        match action {
            "allow" => Self::Allow,
            "deny" => Self::Deny,
            "modify" => Self::Modify,
            _ => Self::Unrecognized,
        }
    }

    /// The stored request decision.
    pub(crate) fn decision(self) -> RequestDecision {
        match self {
            Self::Allow => RequestDecision::Allowed,
            Self::Deny => RequestDecision::Denied,
            Self::Modify | Self::Unrecognized => RequestDecision::Modified,
        }
    }

    /// The input scheduled to continue the source turn.
    pub(crate) fn schedule_text(self) -> &'static str {
        match self {
            Self::Allow => "Continue the approved operation exactly once.",
            Self::Deny => "The reviewed command was denied.",
            Self::Modify | Self::Unrecognized => "Continue with the reviewed alternative.",
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct DecisionWrite {
    pub rules: Vec<crate::btcc::PermissionRuleRow>,
    pub(crate) composer_mode: Option<crate::btcc::AccessMode>,
    pub(crate) request_ref: String,
    pub(crate) owner_session_id: String,
    pub(crate) source_session_id: String,
    pub(crate) action: AuthorityAction,
    pub(crate) allow_scope: String,
    pub(crate) permission: Option<ConversationPermission>,
    pub(crate) alternative_input: Option<String>,
    pub(crate) now: String,
}
#[derive(Clone, Debug)]
pub(crate) struct OutcomeWrite {
    pub(crate) request_ref: String,
    pub(crate) source_work_id: String,
    pub(crate) status: String,
    pub(crate) receipt_json: Option<String>,
    pub(crate) now: String,
}

pub(crate) trait AuthorityRepository {
    fn add_permission_rule(&mut self, row: &crate::btcc::PermissionRuleRow) -> AuthorityResult<()>;
    fn revoke_permission_rule(&mut self, id: &str, now: &str) -> AuthorityResult<()>;
    fn has_permission(&mut self, grant_ref: &str) -> AuthorityResult<bool>;
    fn revoke_permissions(&mut self, grants: &[(String, String)], now: &str)
    -> AuthorityResult<()>;
    fn revoke_permission(&mut self, owner: &str, grant_ref: &str, now: &str)
    -> AuthorityResult<()>;
    fn find_identity(&mut self, sha: &str) -> AuthorityResult<Option<AuthorityRecord>>;
    fn has_open_question(&mut self, owner: &str) -> AuthorityResult<bool>;
    fn find_slot(
        &mut self,
        record: &AuthorityAdmissionInput,
        generation: i64,
    ) -> AuthorityResult<Option<AuthorityRecord>>;
    fn insert(&mut self, record: &AuthorityRecord, mode: &AccessMode) -> AuthorityResult<()>;
    fn find_ref(&mut self, request_ref: &str) -> AuthorityResult<Option<AuthorityRecord>>;
    fn decide(&mut self, write: DecisionWrite) -> AuthorityResult<Option<AuthorityRecord>>;
    fn settle_question_followup(&mut self, request_ref: &str) -> AuthorityResult<()>;
    fn settle_deferred_question(
        &mut self,
        owner: &str,
        request_ref: &str,
        receipt: &str,
        now: &str,
    ) -> AuthorityResult<()>;
    fn record_question_followup(
        &mut self,
        request_ref: &str,
        response: &str,
        now: &str,
    ) -> AuthorityResult<()>;
    fn question_origin(&self, request: &str) -> AuthorityResult<Option<ScheduleRunContext>>;
    fn claim_question_apply(&mut self, request_ref: &str) -> AuthorityResult<bool>;
    fn finish_question_apply(&mut self, request_ref: &str) -> AuthorityResult<()>;
    fn record_outcome(&mut self, write: OutcomeWrite) -> AuthorityResult<()>;
    fn close_self(&mut self, session: &str, reason: &str, now: &str) -> AuthorityResult<usize>;
}

/// The user's authority over reviewed operations: requests, decisions and standing permissions.
#[derive(Clone)]
pub struct PrincipalAuthority {
    pub(super) storage: BtccStorage,
    pub(super) permission_targets:
        Arc<std::sync::Mutex<super::permission_management::PermissionCache>>,
    pub(super) collation: Arc<LocaleCollation>,
    pub(super) clock: Arc<dyn Fn() -> String + Send + Sync>,
    pub(super) uuid: Arc<dyn Fn() -> String + Send + Sync>,
}
