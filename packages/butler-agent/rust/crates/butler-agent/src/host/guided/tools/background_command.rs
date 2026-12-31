//! `background_command`: list, status, logs, input and stop of this
//! conversation's own background jobs. Acting on your own job is not a new effect.
use super::{GuidedTools, dispatch::encoded, effect::authority::action_title};
use crate::host::guided::command::BackgroundScope;
use butler_core::json::JsonDocument;
use butler_runtime::background_commands::{WakeOn, WakeRequest};
use butler_turn::btcc::{ModelRoundToolCall, ToolExecutionError, TurnRecord};
use serde_json::{Map, Value, json};

impl GuidedTools {
    /// The conversation a background job belongs to: the App conversation
    /// that owns this session's browser, or the session itself.
    pub(super) async fn job_session(&self) -> String {
        self.subsessions
            .browser_owner(&self.binding.source_session_id)
            .await
            .ok()
            .flatten()
            .unwrap_or_else(|| self.binding.source_session_id.clone())
    }
}

/// The job scope of a `background: true` command, or why it cannot wake this conversation.
pub(super) async fn scope(
    owner: &GuidedTools,
    args: &Map<String, Value>,
) -> Result<Option<BackgroundScope>, &'static str> {
    let background = args.get("background").and_then(Value::as_bool) == Some(true);
    let wake = match args.get("wake") {
        None | Some(Value::Null) => None,
        Some(_) if !background => return Err("wake_needs_background"),
        Some(value) => Some(
            value
                .as_str()
                .and_then(WakeOn::parse)
                .ok_or("wake_invalid")?,
        ),
    };
    if !background {
        return Ok(None);
    }
    let agent = owner.binding.source_session_id.clone();
    let wake = match wake {
        Some(on) => {
            let conversation = owner.subsessions.app_conversation(&agent).await;
            if !matches!(conversation, Ok(Some(_))) {
                return Err("wake_unavailable");
            }
            let title = action_title(args).ok_or("wake_needs_summary")?;
            // The due time stays with this turn: a woken reply is not starting late.
            let run = owner.inherited_run();
            Some(WakeRequest {
                on,
                title,
                access: owner.access_mode().as_str().into(),
                schedule_run: run.and_then(|run| serde_json::to_value(run).ok()),
                started_by: vec![owner.binding.turn_id.clone()],
            })
        }
        None => None,
    };
    Ok(Some(BackgroundScope {
        session: owner.job_session().await,
        agent,
        jobs: owner.app_endpoint.background_commands(),
        wake,
    }))
}

pub(super) fn delegated(turn: &TurnRecord) -> bool {
    matches!(
        turn.context
            .pointer("/executionPolicy/role")
            .and_then(Value::as_str),
        Some("steward" | "worker")
    )
}

/// The result of a command whose scope was refused, with what to fix where the model can.
pub(super) fn refusal(reason: &str, delegated: bool) -> Value {
    let mut refusal = json!({"status":"not_dispatched","reason":reason});
    if reason == "wake_needs_summary" {
        refusal["recovery"] = json!(
            "With wake, summary is shown as the command's name: one line, at most 32 characters, no path, secret or internal detail. Fix summary and call again."
        );
    } else if reason == "wake_unavailable" && delegated {
        refusal["recovery"] = json!(
            "Only the main conversation can be woken. Finish the rest of your work and wait for any Worker still running, then end with record_work_disposition blocked and capability_handoff={code:capability_unavailable_in_child,requested_action:{tool_name:run_command,arguments:{this call's arguments, with absolute paths and cwd}}}. The main conversation is then asked to make this call itself. If more than one command needs a wake, hand over one command that does all of it. Background commands you started stop when you end, so hand over a command that can be started again and only follows work that keeps running on its own, never one that starts that work a second time; files it needs must stay in place. Do not ask for a schedule that checks the same thing."
        );
    }
    refusal
}

pub(super) async fn execute(
    owner: &GuidedTools,
    call: &ModelRoundToolCall,
) -> Result<JsonDocument, ToolExecutionError> {
    let jobs = owner.app_endpoint.background_commands();
    let session = owner.job_session().await;
    let args = &call.arguments;
    let id = args.get("job_id").and_then(Value::as_str).unwrap_or("");
    let agent = &owner.binding.source_session_id;
    let result = match args.get("action").and_then(Value::as_str) {
        Some("list") => {
            let listed = jobs.list(&session);
            let described = listed["jobs"].as_array().map_or(&[][..], Vec::as_slice);
            jobs.read_ends(&session, agent, described).await;
            Ok(listed)
        }
        Some("status") => {
            let status = jobs.status(&session, id);
            if let Ok(state) = &status {
                jobs.read_ends(&session, agent, std::slice::from_ref(state))
                    .await;
            }
            status
        }
        Some("logs") => {
            let since = args.get("since").and_then(Value::as_u64).unwrap_or(0);
            jobs.read_logs(&session, agent, id, since).await
        }
        Some("input") => {
            let text = args.get("text").and_then(Value::as_str).unwrap_or("");
            jobs.input(&session, id, text).await
        }
        Some("stop") => {
            if let Ok(state) = jobs.status(&session, id) {
                jobs.read_ends(&session, agent, &[state]).await;
            }
            jobs.stop(&session, id).await
        }
        _ => Err("invalid_action"),
    };
    encoded(&result.unwrap_or_else(|reason| json!({"status":"not_dispatched","reason":reason})))
}
