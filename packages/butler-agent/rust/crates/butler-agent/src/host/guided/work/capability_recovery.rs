//! After a child's capability hand-back, the parent gets one correction to run the handed-back action.
use butler_turn::btcc::{
    BtccError, CapabilityHandoff, PolicyRole, RequestedCapabilityAction, ToolJournalRecord,
    ToolJournalRepository,
};
use serde_json::Value;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

/// Delivered once per turn execution.
pub(super) struct CapabilityRecovery {
    handoff: CapabilityHandoff,
    journal: Arc<ToolJournalRepository>,
    delivered: AtomicBool,
}

impl CapabilityRecovery {
    pub(super) fn new(
        input: &str,
        granted: &[String],
        role: &PolicyRole,
        journal: Arc<ToolJournalRepository>,
    ) -> Option<Self> {
        let handoff = CapabilityHandoff::from_parent_input(input)?;
        if handoff.requested_action.needs_wake() && *role != PolicyRole::Butler {
            return None;
        }
        granted
            .iter()
            .any(|name| name == &handoff.requested_action.tool_name)
            .then_some(Self {
                handoff,
                journal,
                delivered: AtomicBool::new(false),
            })
    }

    async fn pending(&self, turn: &str) -> Result<bool, BtccError> {
        let action = &self.handoff.requested_action;
        let name = &action.tool_name;
        let needs_wake = action.needs_wake();
        for call in self.journal.list_signatures(turn.into()).await? {
            let wrapped =
                call.tool_name == "tool_call" && call.arguments["id"] == format!("native:{name}");
            if call.tool_name != *name && !wrapped {
                continue;
            }
            let Some(record) = self
                .journal
                .find_for_turn(turn.into(), call.call_id)
                .await?
            else {
                continue;
            };
            let settled = if needs_wake {
                wake_settled(action, record, wrapped)
            } else {
                record.status == "completed"
            };
            if settled {
                return Ok(false);
            }
        }
        Ok(true)
    }

    pub(super) async fn waiting(&self, turn: &str) -> Result<bool, BtccError> {
        Ok(!self.delivered.load(Ordering::SeqCst) && self.pending(turn).await?)
    }

    pub(super) async fn take_instruction(&self, turn: &str) -> Result<Option<String>, BtccError> {
        if !self.waiting(turn).await? {
            return Ok(None);
        }
        if self.delivered.swap(true, Ordering::SeqCst) {
            return Ok(None);
        }
        Ok(Some(self.instruction()))
    }

    pub(super) fn instruction(&self) -> String {
        let action = &self.handoff.requested_action;
        let encoded = serde_json::to_string(action).unwrap_or_default();
        if action.needs_wake() {
            return format!(
                "The child cannot be woken; this conversation can. Complete the requested action here in this Turn through the normal approval path, with background and wake; do not delegate it. Stop a copy you already started without wake. Requested action: {encoded}"
            );
        }
        format!(
            "The child lacked {} but this parent has it. Complete the requested action here in this Turn through the normal approval path (or delegate with that capability granted). Reuse and revise the parent Plan to direct execution. Requested action: {}",
            action.tool_name, encoded
        )
    }
}

fn wake_settled(
    requested: &RequestedCapabilityAction,
    mut record: ToolJournalRecord,
    wrapped: bool,
) -> bool {
    if !matches!(record.status.as_str(), "completed" | "cancelled") {
        return false;
    }
    let arguments = if wrapped {
        record.arguments["arguments"].take()
    } else {
        record.arguments
    };
    let Value::Object(arguments) = arguments else {
        return false;
    };
    let result = record.result.as_ref();
    let error = result.and_then(|result| result.field("error").ok().flatten());
    let decoded_error = error.and_then(|error| serde_json::from_str::<Value>(error).ok());
    let code = decoded_error
        .as_ref()
        .and_then(|error| error["code"].as_str().or_else(|| error.as_str()));
    if matches!(
        code,
        Some("authority_request_denied" | "authority_request_modified")
    ) && let Some(command) = requested.arguments.get("command").and_then(Value::as_str)
        && arguments.get("command").and_then(Value::as_str) == Some(command)
    {
        return true;
    }
    let bare_refusal = error.is_none()
        && result.and_then(|result| result.field("status").ok().flatten())
            == Some(r#""not_dispatched""#);
    RequestedCapabilityAction {
        tool_name: requested.tool_name.clone(),
        arguments,
    }
    .needs_wake()
        && !bare_refusal
        && code != Some("tool_batch_not_executed")
}
