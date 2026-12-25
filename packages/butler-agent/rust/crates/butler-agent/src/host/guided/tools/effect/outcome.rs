//! How a settled effect outcome is reported to the model.

use butler_core::json::JsonDocument;
use butler_turn::btcc::{EffectOutcome, ToolExecutionError};
use serde_json::{Value, json};

use super::{ordinary, receipt_result, wire_error};

pub(super) fn outcome_result(
    outcome: EffectOutcome,
    capability: &str,
    target: &str,
) -> Result<JsonDocument, ToolExecutionError> {
    match outcome {
        EffectOutcome::Applied {
            result,
            receipt,
            replayed,
        } => {
            let mut public = json!({
                "receipt_id":receipt.receipt_id, "capability":receipt.capability,
                "target":receipt.sanitized_target, "applied_at":receipt.applied_at,
                "replayed":replayed,
            });
            if let Some(line) = result
                .field("start_line")
                .map_err(wire_error)?
                .and_then(|raw| serde_json::from_str::<serde_json::Number>(raw).ok())
            {
                public["start_line"] = Value::Number(line);
            }
            receipt_result(&result, &public)
        }
        EffectOutcome::Rejected(error) if super::super::feedback::solvable(&error.code) => {
            contract_feedback(&error.code, &error.message, capability, target)
        }
        EffectOutcome::Rejected(error) => ordinary(&error.code, &error.message, Some("rejected")),
        EffectOutcome::Failed(error) => ordinary(&error.code, &error.message, Some("failed")),
        EffectOutcome::Uncertain { error, .. } => {
            ordinary(&error.code, &error.message, Some("uncertain"))
        }
    }
}

pub(super) fn contract_feedback(
    code: &str,
    message: &str,
    capability: &str,
    target: &str,
) -> Result<JsonDocument, ToolExecutionError> {
    let mut value = json!({"ok":false,"error":{"code":code,"message":message,
        "recoverable":true,"next_action":super::super::feedback::repair(code),
        "required_effect":{"capability":capability,"target":target}}});
    value["error"]["effect_status"] = "rejected".into();
    JsonDocument::from_value(&value).map_err(wire_error)
}
