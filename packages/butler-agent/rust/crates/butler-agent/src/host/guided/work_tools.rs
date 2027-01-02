//! Source Work tool calls over the one bound durable Work service.

mod canon;
mod decode;
mod view;

use butler_core::tool_protocol::ToolName;
use std::sync::Arc;

use serde_json::{Map, Value, json};

use butler_turn::btcc::{
    BtccError, DurableWorkService, RequestedCapabilityAction, WorkTurnScope, WorkView,
};

use super::prompt::work_context;
use decode::Command;

pub(crate) struct GuidedWorkTools {
    service: Arc<DurableWorkService>,
    scope: WorkTurnScope,
    child_tools: Option<Vec<String>>,
    canon: butler_turn::btcc::BtccStorage,
}

impl GuidedWorkTools {
    pub(crate) fn new(
        service: Arc<DurableWorkService>,
        scope: WorkTurnScope,
        canon: butler_turn::btcc::BtccStorage,
    ) -> Self {
        Self {
            service,
            scope,
            child_tools: None,
            canon,
        }
    }

    pub(crate) fn with_child_tools(mut self, tools: Option<Vec<String>>) -> Self {
        self.child_tools = tools;
        self
    }

    pub(crate) fn scope(&self) -> WorkTurnScope {
        self.scope.clone()
    }

    pub(crate) fn is_work_tool(name: &str) -> bool {
        matches!(
            ToolName::parse(name),
            Some(
                ToolName::StartWork
                    | ToolName::ContinueWork
                    | ToolName::ReplaceWorkPlan
                    | ToolName::RecordWorkCheckpoint
                    | ToolName::RecordWorkReview
                    | ToolName::RecordWorkDisposition
            )
        )
    }

    pub(crate) fn repairs_completed_relation(name: &str) -> bool {
        matches!(
            ToolName::parse(name),
            Some(ToolName::StartWork | ToolName::ContinueWork | ToolName::ReplaceWorkPlan)
        )
    }

    pub(crate) async fn execute(
        &self,
        turn_id: &str,
        name: &str,
        args: &Map<String, Value>,
        mutation_call_id: &str,
        prior_tool_call_ids: &[String],
        expected_material_fingerprint: Option<&str>,
    ) -> Result<Value, BtccError> {
        let response = self
            .run(
                turn_id,
                name,
                args,
                mutation_call_id,
                prior_tool_call_ids,
                expected_material_fingerprint,
            )
            .await?;
        Ok(self.mark_outside(name, response).await)
    }

    /// Marks an answer about Work that holds outside text. continue_work also returns the text.
    async fn mark_outside(&self, name: &str, mut response: Value) -> Value {
        match self.service.load_context(self.scope.clone()).await {
            Ok(Some(context)) if context.withheld || context.read_outside => {
                let key = if context.withheld {
                    "outside_content"
                } else {
                    "read_outside"
                };
                response[key] = true.into();
                if name == ToolName::ContinueWork && response["ok"] == true {
                    response["context"] =
                        json!(work_context::render(Some(&context), &self.scope.turn_id));
                }
            }
            Err(_) => response["outside_content"] = true.into(),
            Ok(_) => {}
        }
        response
    }

    async fn run(
        &self,
        turn_id: &str,
        name: &str,
        args: &Map<String, Value>,
        mutation_call_id: &str,
        prior_tool_call_ids: &[String],
        expected_material_fingerprint: Option<&str>,
    ) -> Result<Value, BtccError> {
        if turn_id != self.scope.turn_id {
            return Err(BtccError::relayed(
                "guided_work_tool_turn_mismatch",
                "Work tool owner belongs to a different Turn",
            ));
        }
        if !Self::is_work_tool(name) {
            return Err(BtccError::relayed(
                "guided_work_tool_unknown",
                "This is not a durable Work tool",
            ));
        }
        if name == ToolName::RecordWorkDisposition
            && let Some(work) = self.bound_work().await?
            && args.get("work_id").and_then(Value::as_str) == Some(work.work_id.as_str())
            && settled_by_steward(&work, args.get("disposition").and_then(Value::as_str))?
        {
            return Ok(json!({"ok":true,"already_settled":true,"work":view::success(&work)}));
        }
        if let Some(error) = self.handoff_rejection(args) {
            return Ok(self.rejected(|_| error).await);
        }
        // Source safeBindOpenWork runs outside the tool result catch for these
        // non-relationship mutations; it must not silently choose unrelated Work.
        if !matches!(
            ToolName::parse(name),
            Some(ToolName::StartWork | ToolName::ContinueWork | ToolName::ReplaceWorkPlan)
        ) {
            self.service
                .bind_open_work(self.scope.clone(), None)
                .await?;
        }
        let command = decode::command(
            name,
            args,
            self.scope.clone(),
            mutation_call_id,
            prior_tool_call_ids,
            expected_material_fingerprint,
        );
        let result = match command {
            Ok(command) => self.apply(command).await,
            Err(message) => Err(BtccError::relayed(
                "work_tool_decode_rejected",
                message.to_string(),
            )),
        };
        Ok(match result {
            Ok(work) => json!({"ok":true,"work":view::success(&work)}),
            Err(error) => self.rejected(|work| source_error(&error, work)).await,
        })
    }

    /// A hand-back naming a tool this session can call is model input to
    /// correct, not a runtime fault: the model records its disposition again.
    /// A delegated session can hand back an action that needs a wake.
    fn handoff_rejection(&self, args: &Map<String, Value>) -> Option<Value> {
        let handoff = args.get("capability_handoff")?;
        let tool = handoff["requested_action"]["tool_name"]
            .as_str()
            .unwrap_or_default();
        let message = match &self.child_tools {
            None => "capability_handoff is only for a delegated session. Record the disposition again without it.".to_owned(),
            Some(_) if serde_json::from_value::<RequestedCapabilityAction>(handoff["requested_action"].clone())
                .is_ok_and(|action| action.needs_wake()) => return None,
            Some(tools) if tools.iter().any(|name| name == tool) => format!(
                "{tool} is granted in this session; capability_handoff is only for a tool this session lacks, or for a run_command that needs wake (keep wake in its arguments). Otherwise record the disposition again without capability_handoff, and say in the summary what failed."
            ),
            Some(_) => return None,
        };
        Some(json!({"code":"capability_handoff_rejected","message":message}))
    }

    /// A rejected Work call answers the model with the error and the current Work.
    async fn rejected(&self, error: impl FnOnce(Option<&str>) -> Value) -> Value {
        let context = self
            .service
            .load_context(self.scope.clone())
            .await
            .ok()
            .flatten();
        let mut response = json!({"ok":false,"error":error(
            context.as_ref().map(|context| context.work.work_id.as_str())
        )});
        if let Some(context) = context {
            response["work"] = view::current(&context.work);
        }
        response
    }

    /// Source publication reads the bound Work after the journal commits the
    /// successful result. Plan replacement also binds its newly selected Work.
    pub(crate) async fn accepted_work(&self, name: &str) -> Result<Option<WorkView>, BtccError> {
        if !Self::is_work_tool(name) {
            return Ok(None);
        }
        if name == ToolName::ReplaceWorkPlan {
            self.service
                .bind_open_work(self.scope.clone(), None)
                .await?;
        }
        self.bound_work().await
    }

    pub(crate) fn settled_disposition(
        work: &WorkView,
        requested: Option<&str>,
    ) -> Result<Option<Value>, BtccError> {
        let current = work.status == butler_turn::btcc::DurableWorkStatus::Abandoned
            || work.latest_disposition.as_ref().is_some_and(|disposition| {
                answers(work, requested)
                    && butler_turn::btcc::disposition_material_fingerprint(work)
                        .is_ok_and(|fingerprint| fingerprint == disposition.material_fingerprint)
            });
        Ok(current.then(|| json!({"ok":true,"already_settled":true,"work":view::success(work)})))
    }

    pub(crate) async fn users_work_open(&self) -> Result<bool, BtccError> {
        self.canon
            .users_work_open(self.scope.session_id.clone(), self.scope.turn_id.clone())
            .await
    }

    /// The card looks at the Work the record goes to.
    pub(crate) async fn records_own_work(
        &self,
        name: &str,
        named: Option<&str>,
    ) -> Result<bool, BtccError> {
        let work = if name == ToolName::StartWork {
            // The gate before the card keeps the user's Work open.
            None
        } else {
            let Ok(context) = self.service.load_context(self.scope.clone()).await else {
                return Ok(false);
            };
            let work = context.map(|context| context.work.work_id);
            if named.is_some_and(|id| Some(id) != work.as_deref()) {
                return Ok(false);
            }
            work
        };
        self.canon
            .records_own_work(self.scope.turn_id.clone(), work)
            .await
    }

    pub(crate) async fn holds_outside_text(&self, work: &str) -> (bool, bool) {
        self.canon
            .work_holds_outside(self.scope.turn_id.clone(), work.to_owned())
            .await
            .unwrap_or((true, false))
    }

    pub(crate) async fn bound_work(&self) -> Result<Option<WorkView>, BtccError> {
        self.service
            .bound_work_for_turn(self.scope.turn_id.clone())
            .await
    }

    async fn apply(&self, command: Command) -> Result<WorkView, BtccError> {
        match command {
            Command::Start(input) => self.service.start_work(input).await,
            Command::Continue(input) => self.service.continue_work(input).await,
            Command::Replace(input) => self.replace_canon_plan(input).await,
            Command::Checkpoint(input) => self.service.record_checkpoint(input).await,
            Command::Review(input) => self.service.record_review(input).await,
            Command::Disposition(input) => self.service.record_disposition(input).await,
        }
    }
}

/// A recorded disposition answers a repeated call; other than on closed Work, only the same one.
fn answers(work: &WorkView, requested: Option<&str>) -> bool {
    matches!(
        work.status,
        butler_turn::btcc::DurableWorkStatus::Abandoned
            | butler_turn::btcc::DurableWorkStatus::Completed
    ) || work.latest_disposition.as_ref().is_some_and(|disposition| {
        requested.is_some_and(|requested| json!(disposition.disposition) == requested)
    })
}

fn settled_by_steward(work: &WorkView, requested: Option<&str>) -> Result<bool, BtccError> {
    if work.status == butler_turn::btcc::DurableWorkStatus::Abandoned {
        return Ok(true);
    }
    let Some(disposition) = &work.latest_disposition else {
        return Ok(false);
    };
    Ok(disposition
        .disposition_revision_id
        .starts_with("steward-result-disposition:")
        && answers(work, requested)
        && disposition.material_fingerprint
            == butler_turn::btcc::disposition_material_fingerprint(work)?)
}

fn source_error(error: &BtccError, work: Option<&str>) -> Value {
    if matches!(
        error.code(),
        "canon_epic_refs_multiple" | "canon_epic_not_bound" | "canon_epic_link_conflict"
    ) {
        return json!({"code":error.code(),"message":error.message()});
    }
    if error.code() == "work_transition_guard_unmet"
        && let Some(rest) = error.message().strip_prefix("Work cannot ")
        && let Some((requested, rest)) = rest.split_once(" from ")
        && let Some((stage, rest)) = rest.split_once("; ")
        && let Some((unmet, next)) = rest.split_once(". Next action: ")
    {
        return json!({"code":error.code(),"message":error.message(),
            "current_stage":stage,"requested_action":requested,
            "unmet_guard":unmet,"next_action":next});
    }
    let mut value = json!({"code":"work_update_rejected","message":error.message()});
    if let Some(next) = next_action(error.code(), work) {
        value["next_action"] = next.into();
    }
    value
}

/// The next step for a Work rejection the model can act on; `work` is the
/// turn's current Work, which the rejection also returns.
fn next_action(code: &str, work: Option<&str>) -> Option<String> {
    let named = work.map_or_else(|| "this turn's Work".to_owned(), |id| format!("Work {id}"));
    Some(match code {
        "project_work_turn_already_bound" => format!(
            "This turn already works on {named}. Keep it: call replace_work_plan with start_new false to change its Plan, or record progress on it. Start unrelated Work in a later turn."
        ),
        "project_work_disposition_target_mismatch" | "project_work_closeout_target_mismatch" => {
            format!("Retry with the exact bound work_id: {}", work?)
        }
        "durable_work_plan_missing" | "durable_work_stage_missing" => format!(
            "{named} has no Plan yet. Call replace_work_plan with start_new false first, then retry."
        ),
        "durable_work_open_missing" | "project_work_turn_binding_missing" => {
            "No Work is selected for this turn. Call start_work, or continue_work for the session's open Work, first.".into()
        }
        "project_work_not_open" => format!(
            "{named} is closed. Do not record more on it in this turn; report what was done. New Work starts in a later turn."
        ),
        "project_work_continuation_target_invalid" => {
            "continue_work takes only this session's open current Work. Call start_work for new Work.".into()
        }
        "project_work_checkpoint_precondition_mismatch"
        | "project_work_review_precondition_mismatch"
        | "project_work_progress_revision_mismatch"
        | "project_work_material_fingerprint_mismatch"
        | "project_work_expected_work_mismatch"
        | "project_work_snapshot_unstable" => format!(
            "{named} changed after this call was prepared. Check the current Work returned here, then retry once."
        ),
        "project_work_managed_record_invalid"
        | "project_work_publication_uncertain"
        | "project_work_publication_not_applied" => {
            "This Work's progress could not be saved or confirmed. Do not retry Work tools in this turn; finish the request and say its progress may not have been saved.".into()
        }
        _ => return None,
    })
}
