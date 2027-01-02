//! App subsession read and control contracts.
use super::{ApplicationFuture, GatewayApplicationError};
use serde_json::Value;
use std::collections::HashSet;

pub struct AppWorkerActivitySourcePage {
    pub children: Vec<Value>,
    pub after: Option<(String, String, String)>,
}

pub struct AppBackgroundRun {
    pub session_id: String,
    pub turn_id: String,
    pub prompt: String,
    pub controls: butler_turn::btcc::ExecutionControls,
    pub hard_deadline: std::time::Duration,
}

pub struct AppBackgroundRunResult {
    pub text: String,
}

/// What the runtime still holds that will move work forward.
#[derive(Clone, Debug, Default)]
pub struct AppLiveWork {
    /// Turns routed by a pending or processing record, or by an open request.
    pub turns: HashSet<String>,
    /// Sessions routed the same way.
    pub sessions: HashSet<String>,
    /// Candidate turns that have a processed or failed record.
    pub settled_turns: HashSet<String>,
}

/// The repair's child pass, with the live read the App pass reuses.
#[derive(Clone, Debug, Default)]
pub struct AppChildRepair {
    pub failed: u64,
    pub cancelled: u64,
    pub live: AppLiveWork,
}

pub trait AppSubsessionPort: Send + Sync {
    fn run_background(&self, _run: AppBackgroundRun) -> ApplicationFuture<AppBackgroundRunResult> {
        Box::pin(async { Err(GatewayApplicationError::internal()) })
    }

    fn turn_silent(&self, _turn_id: String) -> ApplicationFuture<()> {
        Box::pin(async { Ok(()) })
    }

    /// Revisit waiting Worker dispatches after a settings mutation.
    fn worker_settings_changed(&self) -> ApplicationFuture<()> {
        Box::pin(async { Ok(()) })
    }

    /// Parent/child identities whose durable execution projection changed.
    fn changes(&self) -> Option<tokio::sync::broadcast::Receiver<(String, String)>> {
        None
    }

    /// Change-driven graph invalidations from canonical plan/delegation writes.
    fn graph_changes(&self) -> Option<tokio::sync::broadcast::Receiver<String>> {
        None
    }

    /// Read-only execution presence for the requested visible parent sessions.
    fn running_parents(&self, _parents: Vec<String>) -> ApplicationFuture<Vec<String>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    /// Unfinished delegated subtasks of the requested visible parent sessions.
    fn open_subtasks(
        &self,
        _parents: Vec<String>,
    ) -> ApplicationFuture<Vec<butler_turn::btcc::OpenSubtask>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    /// Runtime Turns of a conversation suspended on delegated work.
    fn turns_waiting_on_delegation(&self, _parent: String) -> ApplicationFuture<Vec<String>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    /// Whether a Steward at work below one of the conversations holds open Work the turn may not close.
    fn users_work_held_below(&self, _turn: String, _roots: Vec<String>) -> ApplicationFuture<bool> {
        Box::pin(async { Err(GatewayApplicationError::internal()) })
    }

    /// Stops every open delegation below a removed conversation.
    fn cancel_subtree(&self, _parent: String) -> ApplicationFuture<()> {
        Box::pin(async { Ok(()) })
    }

    /// Live work, with which of `candidate_turns` already settled.
    fn live_work(&self, _candidate_turns: Vec<String>) -> ApplicationFuture<AppLiveWork> {
        Box::pin(async { Err(GatewayApplicationError::internal()) })
    }

    /// Reads open relations, then `live_work`, then closes orphaned and dead ones.
    fn repair_children(
        &self,
        _open_sessions: HashSet<String>,
        _candidate_turns: Vec<String>,
    ) -> ApplicationFuture<AppChildRepair> {
        Box::pin(async { Err(GatewayApplicationError::internal()) })
    }

    fn user_work_present(&self) -> ApplicationFuture<bool> {
        Box::pin(async { Err(GatewayApplicationError::internal()) })
    }

    fn activity_cursor_parents(
        &self,
        _worker: String,
        _history: bool,
        _parent: Option<String>,
    ) -> ApplicationFuture<Option<Vec<String>>> {
        Box::pin(async { Ok(None) })
    }

    fn activity_page(
        &self,
        _history: bool,
        _after: Option<(String, String, String)>,
        _parent: Option<String>,
        _limit: usize,
    ) -> ApplicationFuture<Option<AppWorkerActivitySourcePage>> {
        Box::pin(async { Ok(None) })
    }
    fn task_graph_read(&self, _query: AppTaskGraphQuery) -> ApplicationFuture<Value> {
        Box::pin(async { Err(GatewayApplicationError::internal()) })
    }
    fn projection(
        &self,
        session_id: String,
        page: Option<AppSessionViewPage>,
    ) -> ApplicationFuture<Value>;
    fn cancel(&self, parent_session_id: String, relation_id: String) -> ApplicationFuture<Value>;
    fn resume(&self, parent_session_id: String, relation_id: String) -> ApplicationFuture<Value>;
    fn read_operation_output_chunks(
        &self,
        turn_id: String,
        request_id: String,
        result_id: String,
    ) -> ApplicationFuture<Vec<super::super::operation_output::OperationOutputChunk>>;
}

#[derive(Clone, Debug, Default)]
pub struct AppSessionViewPage {
    pub after_cursor: Option<u64>,
    pub before_cursor: Option<u64>,
    pub limit: usize,
}

/// Read-only graph scope, with revision-bound keyset pages.
#[derive(Clone, Debug)]
pub struct AppTaskGraphQuery {
    pub scope: butler_turn::btcc::TaskGraphScope,
    pub revision: Option<String>,
    pub cursor: Option<String>,
    pub limit: usize,
    /// Internal SSE snapshots; HTTP conversation lists remain summaries.
    pub include_nodes: bool,
}
