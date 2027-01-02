//! The turn-scoped profile tool over the runtime-owned ProfileService.
//! Source classifies the summary as effect-free.

use butler_core::tool_protocol::ToolName;
use serde_json::{Map, Value, json};

use butler_core::json::JsonDocument;
use butler_memory::profile::ProfileError;
use butler_turn::btcc::{ModelRoundToolCall, ToolExecutionError};

use super::GuidedTools;
use butler_memory::profile::ProfileCode;

pub(super) fn supports(name: &str) -> bool {
    ToolName::parse(name) == Some(ToolName::SummarizeUserProfile)
}

pub(super) async fn execute(
    owner: &GuidedTools,
    call: &ModelRoundToolCall,
) -> Result<JsonDocument, ToolExecutionError> {
    let locale = if text(&call.arguments, "locale") == Some("en") {
        "en"
    } else {
        "ko"
    };
    let result = owner
        .profile
        .reflective_summary(locale)
        .await
        .and_then(profile_value);
    match result {
        Ok(value) => encoded(&value),
        Err(error) => encoded(&json!({"ok":false,"error":{
            "code":error.code(),
            "message":error.message()
        }})),
    }
}

fn profile_value(value: impl serde::Serialize) -> Result<Value, ProfileError> {
    serde_json::to_value(value).map_err(|error| {
        ProfileError::new(ProfileCode::ProfileResultInvalid, error.to_string()).with_source(error)
    })
}

fn text<'a>(args: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    args.get(key).and_then(Value::as_str)
}

fn encoded(value: &Value) -> Result<JsonDocument, ToolExecutionError> {
    JsonDocument::from_value(value).map_err(|error| {
        ToolExecutionError::Integrity(butler_turn::btcc::BtccError::relayed(
            "guided_profile_result_json",
            error.to_string(),
        ))
    })
}
