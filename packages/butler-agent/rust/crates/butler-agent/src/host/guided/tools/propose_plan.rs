//! The mark that shows a plan-mode reply as a proposal; closeout reads it from the journal.
use super::{GuidedTools, dispatch::encoded};
use butler_turn::btcc::{ModelRoundToolCall, ToolExecutionError};
use serde_json::{Value, json};

const TITLE_LIMIT: usize = 200;

pub(super) fn execute(
    owner: &GuidedTools,
    call: &ModelRoundToolCall,
) -> Result<butler_core::json::JsonDocument, ToolExecutionError> {
    let title = call
        .arguments
        .get("title")
        .and_then(Value::as_str)
        .map(butler_core::public_text::trim_js_whitespace)
        .unwrap_or_default();
    if title.is_empty() || title.chars().count() > TITLE_LIMIT {
        return encoded(
            &json!({"ok":false,"error":{"code":"invalid_title","message":"Resend with a title of 1 to 200 characters.","recoverable":true}}),
        );
    }
    if !owner.binding.plan_mode {
        return encoded(
            &json!({"ok":false,"error":{"code":"plan_mode_off","message":"Plan mode is off, so nothing was marked. Do the request instead of proposing it.","recoverable":true}}),
        );
    }
    encoded(
        &json!({"ok":true,"message":"Marked as a proposal. If you have not yet written the whole proposal as your reply, write it now; do not repeat it."}),
    )
}
