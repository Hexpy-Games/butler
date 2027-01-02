use serde_json::Value;

use super::{AuthorityRequestProjection, folder_offer};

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
    /// The exact call, when an identical one the user allowed earlier in this turn may answer it.
    pub turn_action: Option<Value>,
    /// Nobody can answer (D8): report `Unattended` instead of storing a wait.
    pub unattended: bool,
}

impl AuthorityAdmissionInput {
    pub(in crate::btcc::authority) fn permission_applies(&self) -> bool {
        self.honor_standing_permission
            && self.normalized_input.get("always_confirm") != Some(&Value::Bool(true))
            && self.capability != "browser_wait_for_user"
    }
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
    Unattended {
        /// Whether a saved permission could have answered it.
        permission_applies: bool,
    },
}
