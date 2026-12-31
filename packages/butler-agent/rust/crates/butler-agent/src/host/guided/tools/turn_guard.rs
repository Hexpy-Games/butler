//! Per-turn access state beyond the pure decision: whether the turn already
//! read external content (D5), and whether anyone can answer an approval at
//! all (D8: unattended schedule runs never wait).

use butler_core::json::JsonDocument;
use butler_turn::btcc::{
    AccessDecision, AccessMode, AuthorityLoopContinuation, BtccError, CapabilityKind, GrantUse,
    InheritedReading, PolicyRole, ScheduleRunContext, ToolExecutionError, TurnTaint, outside_run,
    user_schedule, user_typed,
};
use futures_util::FutureExt;
use parking_lot::Mutex;
use serde_json::{Map, Value, json};
use std::sync::Arc;

use super::GuidedTools;

/// The continuation extension that carries the taint across a suspension.
const TAINT_KEY: &str = "turnTaint";
/// The continuation extension that carries the turn's web provenance and
/// search result ids across a suspension.
const WEB_KEY: &str = "turnWeb";

/// What a turn starts with: whether anyone attends it, and its taint.
#[derive(Clone, Debug)]
pub(crate) struct TurnGuard {
    pub(super) schedule_run: Option<butler_turn::btcc::ScheduleRunContext>,
    pub(super) initial_taint: TurnTaint,
    pub(super) sites: MessageSites,
    delivered: bool,
    pub(super) inherited: Option<Vec<String>>,
    ordered_by: Option<String>,
    /// The user wrote this turn's message: the App did not compose it (no
    /// `appPosted`, no `messageOrigin`) and no schedule posted it.
    pub(super) user_started: bool,
    /// The user asked for this turn: typed it in Butler's own chat, or made the schedule it runs.
    requested: bool,
    pub(super) owning_schedule: Option<OwningSchedule>,
}

/// How the turn's message supplies web addresses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum MessageSites {
    /// Addresses in the message count.
    Message,
    /// Only the follow-up's extracted words count.
    UserWords,
    /// Use extracted user words and exact search results.
    Delivery,
}

/// The schedule whose current permission also limits this run.
#[derive(Clone, Debug)]
pub(super) struct OwningSchedule {
    pub(super) automation_id: String,
    pub(super) last_read: Arc<Mutex<ScheduleRead>>,
}

#[derive(Debug, Default)]
pub(super) struct ScheduleRead {
    pub(super) mode: Option<AccessMode>,
    pub(super) failure_logged: bool,
}

impl TurnGuard {
    pub(crate) fn new(
        context: &Value,
        restored: Option<&AuthorityLoopContinuation>,
        lineage_schedule: Option<String>,
        role: &PolicyRole,
    ) -> Self {
        let owning_schedule = lineage_schedule
            .or_else(|| {
                context["scheduleRun"]["automation_id"]
                    .as_str()
                    .map(str::to_owned)
            })
            .filter(|id| !id.is_empty())
            .map(|automation_id| OwningSchedule {
                automation_id,
                last_read: Arc::default(),
            });
        let user_started = user_typed(context);
        let requested = (user_started && *role == PolicyRole::Butler) || user_schedule(context);
        let delivered = outside_run(context).is_some_and(|run| run.delivered);
        let schedule_run = context
            .get("scheduleRun")
            .cloned()
            .and_then(|run| serde_json::from_value::<ScheduleRunContext>(run).ok());
        let exact_addresses = schedule_run.as_ref().is_some_and(|run| run.exact_addresses);
        Self {
            owning_schedule,
            schedule_run,
            initial_taint: initial_taint(context, restored),
            sites: if delivered || exact_addresses {
                MessageSites::Delivery
            } else if context["messageOrigin"] == "question_followup" {
                MessageSites::UserWords
            } else {
                MessageSites::Message
            },
            delivered,
            inherited: None,
            ordered_by: None,
            user_started,
            requested,
        }
    }

    /// The turn is handed text that came from outside reading: it starts as if it had read it,
    /// and addresses in that text are not found.
    pub(crate) fn inherit(&mut self, reading: InheritedReading) {
        if self.initial_taint == TurnTaint::Clean {
            self.initial_taint = TurnTaint::External;
        }
        if self.sites == MessageSites::Message {
            self.sites = MessageSites::UserWords;
        }
        self.inherited = Some(reading.sources);
        self.ordered_by = reading.ordered_by;
    }

    pub(crate) fn ordered_by(&self) -> Option<&str> {
        self.ordered_by.as_deref()
    }
}

/// A delete is irreversible, and a message the user did not write may carry
/// content Butler read, so such a turn always asks.
pub(super) fn unrequested_delete(
    owner: &GuidedTools,
    kind: CapabilityKind,
    decision: AccessDecision,
) -> AccessDecision {
    if kind == CapabilityKind::SessionDelete
        && !owner.binding.turn_guard.user_started
        && !matches!(decision, AccessDecision::Deny(_))
    {
        AccessDecision::Ask(GrantUse::Ignore)
    } else {
        decision
    }
}

/// The taint a turn starts with: restored from its authority continuation,
/// set by an outside message origin, or external when the user message
/// carries attachments.
fn initial_taint(context: &Value, restored: Option<&AuthorityLoopContinuation>) -> TurnTaint {
    let resumed = restored
        .and_then(|continuation| continuation.extensions.get(TAINT_KEY))
        .and_then(Value::as_str);
    if resumed == Some("connector_event") || outside_run(context).is_some() {
        return TurnTaint::ConnectorEvent;
    }
    let attached = context
        .get("attachments")
        .and_then(Value::as_array)
        .is_some_and(|items| !items.is_empty());
    if resumed == Some("external") || attached || context["messageOrigin"] == "command_event" {
        TurnTaint::External
    } else {
        TurnTaint::Clean
    }
}

/// Restore what the turn found and the result ids it handed out before a
/// suspension. Deliveries use exact search result URLs. Deliveries and
/// question follow-ups discover URLs only from the extracted words.
pub(super) fn restore_web(
    session: &butler_runtime::web_access::WebSession,
    message: &str,
    user_words: &str,
    sites: MessageSites,
    restored: Option<&AuthorityLoopContinuation>,
) {
    if let Some(saved) = restored.and_then(|continuation| continuation.extensions.get(WEB_KEY)) {
        session.restore(saved);
    }
    match sites {
        MessageSites::Message => {
            for url in super::dispatch::web_provenance(message) {
                session.discover(&url);
            }
        }
        MessageSites::UserWords => (),
        MessageSites::Delivery => session.exact_results(),
    }
    for url in super::dispatch::web_provenance(user_words) {
        session.discover_user(&url);
    }
}

/// Tools whose results bring in content from the web, a connector or a page,
/// including a command that reaches the network.
pub(super) fn reads_external(name: &str, args: &Value) -> bool {
    (name == "run_command" && args["state_effect"] == "remote_observation")
        || matches!(
            name,
            "browse"
                | "web_search"
                | "web_read"
                | "browser_read"
                | "call_mcp_tool"
                | "read_mcp_resource"
                | "connector_fetch"
                | "browser_open"
                | "browser_observe"
                | "browser_act"
                | "browser_selection"
                | "browser_devtools"
                | "browser_screenshot"
                | "browser_tabs"
        )
}

/// Butler's own store says the result holds text from a turn that began outside.
pub(super) fn holds_outside(result: &JsonDocument) -> bool {
    result.field("outside_content").ok().flatten() == Some("true")
}

pub(super) fn holds_external(result: &JsonDocument) -> bool {
    result.field("external_content").ok().flatten() == Some("true")
}

impl GuidedTools {
    pub(super) fn taint(&self) -> TurnTaint {
        *self.turn_taint.lock()
    }

    /// The turn read content from outside the project and the user.
    pub(super) fn mark_external(&self) {
        let mut taint = self.turn_taint.lock();
        if *taint == TurnTaint::Clean {
            *taint = TurnTaint::External;
        }
    }

    /// The turn opened text an outside turn left. Only a turn the user
    /// asked for keeps its permission; any other counts as begun outside.
    pub(super) async fn mark_opened(&self) {
        if self.binding.turn_guard.requested {
            self.mark_external();
        } else {
            *self.turn_taint.lock() = TurnTaint::ConnectorEvent;
            self.restrict_addresses_after_connector_mark().await;
        }
    }

    /// Apply the address rule after raising the connector mark. Keep the query
    /// for the binding even if a caller is cancelled while waiting for it.
    async fn restrict_addresses_after_connector_mark(&self) {
        self.exact_addresses
            .get_or_init(|| {
                let journal = self.journal.clone();
                let turn_id = self.binding.turn_id.clone();
                let web_session = self.web_session.clone();
                async move {
                    let exact = !journal.requested_by_user(turn_id).await.unwrap_or(false);
                    if exact {
                        web_session.exact_results();
                    }
                    exact
                }
                .boxed()
                .shared()
            })
            .clone()
            .await;
    }

    /// An approved read or command of `call_id` reached beyond the project: it
    /// is external content (D5), for this binding and for a restored one.
    pub(super) async fn mark_widened(&self, call_id: &str) -> Result<(), ToolExecutionError> {
        self.mark_external();
        self.journal
            .mark_external(self.binding.turn_id.clone(), call_id.into())
            .await
            .map_err(|error| ToolExecutionError::Integrity(error.into()))
    }

    /// Records the taint a finished call of `effective_name` brings in.
    pub(super) fn observe_result(&self, effective_name: &str, args: &Value) {
        if reads_external(effective_name, args) {
            self.mark_external();
        }
    }

    /// What the turn was already given before this binding, as when it is
    /// retried after the agent stopped: its finished calls set the marks they
    /// set when they ran. A mark is only ever raised.
    pub(crate) async fn restore_marks(&self) -> Result<(), BtccError> {
        let calls = self
            .journal
            .completed_marks(self.binding.turn_id.clone())
            .await
            .map_err(BtccError::from)?;
        for (name, external, opened) in calls {
            if super::resume::reads_tool_output(&name) {
                self.state.lock().has_other_tool_result = true;
            }
            if opened {
                self.mark_opened().await;
            } else if external {
                self.mark_external();
            }
        }
        Ok(())
    }

    pub(super) fn taint_extensions(&self) -> Map<String, Value> {
        let mut extensions = Map::new();
        match self.taint() {
            TurnTaint::Clean => (),
            TurnTaint::External => {
                extensions.insert(TAINT_KEY.into(), "external".into());
            }
            TurnTaint::ConnectorEvent => {
                extensions.insert(TAINT_KEY.into(), "connector_event".into());
            }
        }
        if let Some(web) = self.web_session.snapshot() {
            extensions.insert(WEB_KEY.into(), web);
        }
        extensions
    }

    pub(super) async fn refresh_instruction_context(&self) -> Result<(), ToolExecutionError> {
        let run = self
            .subsessions
            .instruction_run_context(&self.binding.source_session_id)
            .await
            .map_err(ToolExecutionError::Integrity)?;
        // Outside text opened in this session or below it makes this turn ask without changing its instructions.
        if self
            .subsessions
            .began_outside(&self.binding.source_session_id)
            .await
            .map_err(ToolExecutionError::Integrity)?
        {
            *self.turn_taint.lock() = TurnTaint::ConnectorEvent;
            self.restrict_addresses_after_connector_mark().await;
        }
        if let Some(run) = run {
            if run.delivered || run.exact_addresses {
                self.web_session.exact_results();
            }
            *self.instruction_run.lock() = Some(run);
        }
        Ok(())
    }

    pub(in crate::host::guided) fn current_run(
        &self,
    ) -> Option<butler_turn::btcc::ScheduleRunContext> {
        self.instruction_run
            .lock()
            .clone()
            .or_else(|| self.binding.turn_guard.schedule_run.clone())
            .map(|mut run| {
                // Older schedule contexts have no switch snapshot; keep them off.
                if run.browser.is_none()
                    && !run.connector_event
                    && (run.unattended || !run.automation_id.is_empty() || !run.run_id.is_empty())
                {
                    run.browser = Some(Default::default());
                }
                run
            })
    }

    pub(super) fn unattended(&self) -> bool {
        self.current_run().is_some_and(|run| run.unattended)
    }

    /// Browser switches apply to schedules, not standalone connector events.
    pub(super) fn schedule_run(&self) -> Option<butler_turn::btcc::ScheduleRunContext> {
        self.current_run().filter(|run| run.browser.is_some())
    }

    /// The run's attendance, browser options and connector provenance pass to the turns it causes. Its due time does not: only the turn the scheduler started can be late.
    pub(super) fn inherited_run(&self) -> Option<butler_turn::btcc::ScheduleRunContext> {
        let exact_addresses =
            self.exact_addresses.get().and_then(|query| query.peek()) == Some(&true);
        let connector_event = self.taint() == TurnTaint::ConnectorEvent;
        let mut result = self
            .current_run()
            .or_else(|| connector_event.then(ScheduleRunContext::attended))?;
        result.connector_event |= connector_event;
        result.delivered |= self.binding.turn_guard.delivered;
        result.exact_addresses |= exact_addresses
            || self
                .binding
                .turn_guard
                .schedule_run
                .as_ref()
                .is_some_and(|run| run.exact_addresses);
        result.scheduled_at = None;
        Some(result)
    }
}

/// What a grant for `capability` would cover, for the run report.
fn grant_kind(capability: &str) -> &'static str {
    match capability {
        // A remote observation is a contained writing command; network is open.
        "run_command" | "run_command_remote_observation" => "command",
        "call_mcp_tool" => "connector",
        "web_search" | "web_read" | "browser_read" => "web_request",
        "write_file" | "edit_file" => "file_edit",
        "read_file" | "list_files" | "grep_files" => "file_read",
        "create_automation" | "update_automation" | "delete_automation" | "run_due_automations" => {
            "schedule"
        }
        "set_wallpaper" | "save_wallpaper_module" => "settings",
        "start_topic_conversation" | "manage_conversation_sessions" => "conversation",
        name if name.starts_with("browser_") => "browser",
        _ => "other",
    }
}

/// D8: the result an unattended run gets instead of an approval it cannot
/// receive. No authority request exists; the run reports the skipped step.
pub(super) fn unattended_result(
    owner: &GuidedTools,
    capability: &str,
    subject: &str,
) -> Result<JsonDocument, ToolExecutionError> {
    let value = unattended_feedback(owner, capability, subject);
    JsonDocument::from_value(&value).map_err(super::effect::wire_error)
}

pub(super) fn unattended_feedback(owner: &GuidedTools, capability: &str, subject: &str) -> Value {
    json!({"ok":false,"error":{
        "reason": (owner.taint() != TurnTaint::Clean)
            .then_some("This run read outside content, so the step needs a fresh permission."),
        "code":"schedule_permission_required",
        "message":"This scheduled run cannot ask for permission, so this step did not run.",
        "recoverable":true,
        "required_grant":{"kind":grant_kind(capability),"subject":subject},
        "next_action":super::feedback::repair("schedule_permission_required"),
    }})
}

/// D8 for questions: an unattended run cannot wait for an answer either.
pub(super) fn unattended_question() -> Value {
    json!({"ok":false,"error":{
        "code":"schedule_question_unavailable",
        "message":"This scheduled run cannot ask the user.",
        "recoverable":true,
        "next_action":super::feedback::repair("schedule_question_unavailable"),
    }})
}

/// A denied scheduled action needs a different mode, rather than a waiting review.
pub(super) async fn unattended_denial(
    owner: &GuidedTools,
    call: &butler_turn::btcc::ModelRoundToolCall,
) -> Result<JsonDocument, ToolExecutionError> {
    super::attention::skipped_call(owner, call).await;
    let subject = call
        .arguments
        .get("path")
        .and_then(Value::as_str)
        .unwrap_or(&call.name);
    unattended_result(owner, &call.name, subject)
}

/// The same fail-fast response and run attention for scheduled and Run now turns.
pub(super) async fn schedule_browser_feedback(
    owner: &GuidedTools,
    call: &butler_turn::btcc::ModelRoundToolCall,
    input: &Value,
    target: &str,
    code: &str,
) -> Option<Value> {
    let message = match code {
        "schedule_signin_off" => {
            "This schedule's Use sign-in info option (로그인 정보 사용) is off, so this run cannot use signed-in sites."
        }
        "schedule_payment_off" => {
            "This schedule's Use payment info option (결제 정보 사용) is off, so this run cannot pay."
        }
        _ => return None,
    };
    super::attention::skipped_input(owner, call, input.clone(), target, code).await;
    Some(
        json!({"ok":false,"status":"not_dispatched","reason":code,"error":{
            "code":code,"message":message,"recoverable":true,"next_action":super::feedback::repair(code)
        }}),
    )
}
