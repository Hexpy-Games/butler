//! Pure text projection of canonical conversation parts.

use serde_json::{Map, Value};

use butler_core::json::stringify;

use super::{ConversationMessageWithParts, ConversationPart, ConversationPartKind};

/// Whether a message's text includes its tool call and result parts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolParts {
    Include,
    Exclude,
}

/// A message's text, optionally with its tool parts.
pub fn text_for_message(message: &ConversationMessageWithParts, tools: ToolParts) -> String {
    let mut parts = Vec::new();
    let mut attachments = Vec::new();
    for part in &message.parts {
        if tools == ToolParts::Exclude
            && matches!(
                part.kind,
                ConversationPartKind::ToolCall | ConversationPartKind::ToolResult
            )
        {
            continue;
        }
        let Some(text) = text_for_part(part) else {
            continue;
        };
        let text = butler_core::public_text::trim_js_whitespace(&text);
        if text.is_empty() {
            continue;
        }
        if part.kind == ConversationPartKind::AttachmentRef {
            attachments.push(text.to_owned());
        } else {
            parts.push(text.to_owned());
        }
    }
    let mut text = parts.join(" ");
    if !attachments.is_empty() {
        text.push_str("\nattachments: ");
        text.push_str(&attachments.join(" "));
    }
    text
}

/// A part's text, if it has any.
pub fn text_for_part(part: &ConversationPart) -> Option<String> {
    let object = part.content_json.as_object();
    match part.kind {
        ConversationPartKind::Text => object_string(object, "text"),
        ConversationPartKind::MessageContent => message_content_references(&part.content_json),
        ConversationPartKind::AttachmentRef => {
            if object_string(object, "kind").as_deref() == Some("doc") {
                let id = object_string(object, "id")?;
                let title = object_string(object, "title")?;
                return Some(format!(
                    "[document:{id} {}]",
                    serde_json::to_string(&title).ok()?
                ));
            }
            if object_string(object, "kind").as_deref() == Some("image") {
                return Some(format!("[image:{}]", object_string(object, "id")?));
            }
            let file_name =
                object_string(object, "fileName").or_else(|| object_string(object, "filename"));
            let id = object_string(object, "id");
            let label = [file_name, id]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(":");
            Some(format!(
                "[attachment:{}]",
                if label.is_empty() { "ref" } else { &label }
            ))
        }
        ConversationPartKind::SummaryRef => {
            object_string(object, "summary_id").or_else(|| Some("[summary_ref]".into()))
        }
        ConversationPartKind::ToolCall => Some(format!(
            "[tool_call:{}:{}]",
            object_string(object, "safeToolName")
                .or_else(|| object_string(object, "toolName"))
                .or_else(|| object_string(object, "name"))
                .unwrap_or_else(|| "tool".into()),
            part.tool_call_id.as_deref().unwrap_or("unknown")
        )),
        ConversationPartKind::ToolResult => {
            let label = object_string(object, "safeLabel")
                .or_else(|| object_string(object, "status"))
                .unwrap_or_else(|| {
                    if object
                        .and_then(|value| value.get("ok"))
                        .and_then(Value::as_bool)
                        == Some(false)
                    {
                        "failed".into()
                    } else {
                        "complete".into()
                    }
                });
            Some(format!(
                "[tool_result:{label}:{}]",
                part.parent_tool_call_id
                    .as_deref()
                    .or(part.tool_call_id.as_deref())
                    .unwrap_or("unknown")
            ))
        }
    }
}

// Passthrough: conversation part content keyed by part kind; tool/provider payloads.
fn message_content_references(value: &Value) -> Option<String> {
    let object = value.as_object()?;
    if object.get("version").and_then(Value::as_f64) != Some(1.0) {
        return None;
    }
    let parts = object.get("parts")?.as_array()?;
    if parts.len() > 1000 || !parts.iter().all(valid_message_part) {
        return None;
    }
    let mut projected = Vec::new();
    for (kind, label) in [("session_ref", "session"), ("project_ref", "project")] {
        let refs = parts
            .iter()
            .filter(|part| part.get("type").and_then(Value::as_str) == Some(kind))
            .map(|part| projected_reference(kind, part))
            .collect::<Vec<_>>();
        if !refs.is_empty() {
            projected.push(format!(
                "[user {label} references: {}]",
                stringify(&Value::Array(refs)).ok()?
            ));
        }
    }
    if let Some(quotes) = object
        .get("quotes")
        .and_then(Value::as_array)
        .filter(|quotes| !quotes.is_empty())
    {
        let quotes = quotes
            .iter()
            .map(|quote| {
                if quote["outside"] == true {
                    serde_json::json!({"from":quote["from"],"outside":true})
                } else {
                    serde_json::json!({"from":quote["from"],"text":quote["text"]})
                }
            })
            .collect::<Vec<_>>();
        projected.push(format!(
            "[user quotes: {}]",
            stringify(&Value::Array(quotes)).ok()?
        ));
    }
    (!projected.is_empty()).then(|| projected.join(" "))
}

/// A project reference is only its id and sent name; anything else it carries is not
/// shown, so history never presents client text as a server-resolved project field.
fn projected_reference(kind: &str, part: &Value) -> Value {
    if kind != "project_ref" {
        return part.clone();
    }
    serde_json::json!({"type": kind, "projectId": part["projectId"], "titleSnapshot": part["titleSnapshot"]})
}

// Passthrough: conversation part content keyed by part kind; tool/provider payloads.
fn valid_message_part(value: &Value) -> bool {
    let Some(object) = value.as_object() else {
        return false;
    };
    match object.get("type").and_then(Value::as_str) {
        Some("text") => object.get("text").is_some_and(Value::is_string),
        Some("session_ref") => {
            object
                .get("sessionId")
                .and_then(Value::as_str)
                .is_some_and(|value| {
                    !butler_core::public_text::trim_js_whitespace(value).is_empty()
                })
                && object.get("titleSnapshot").is_some_and(Value::is_string)
        }
        Some("project_ref") => {
            object
                .get("projectId")
                .and_then(Value::as_str)
                .is_some_and(|value| {
                    !butler_core::public_text::trim_js_whitespace(value).is_empty()
                        && value.encode_utf16().count() <= 256
                })
                && object
                    .get("titleSnapshot")
                    .and_then(Value::as_str)
                    .is_some_and(|value| value.encode_utf16().count() <= 500)
        }
        Some("project_source_ref") => valid_project_ref(object),
        _ => false,
    }
}

fn valid_project_ref(object: &Map<String, Value>) -> bool {
    let text = |key| object.get(key).and_then(Value::as_str);
    let source = object.get("source").and_then(Value::as_object);
    let topic_valid = object.get("topic").is_none_or(|value| {
        value.as_str().is_some_and(|topic| {
            !butler_core::public_text::trim_js_whitespace(topic).is_empty()
                && topic.encode_utf16().count() <= 80
        })
    });
    text("projectId").is_some_and(|value| !value.is_empty() && value.encode_utf16().count() <= 256)
        && text("titleSnapshot").is_some_and(|value| value.encode_utf16().count() <= 500)
        && topic_valid
        && source.is_some_and(|source| {
            matches!(
                source.get("kind").and_then(Value::as_str),
                Some("work" | "task" | "plan" | "spec" | "report" | "message" | "reference")
            ) && source
                .get("id")
                .and_then(Value::as_str)
                .is_some_and(|value| !value.is_empty() && value.encode_utf16().count() <= 256)
                && source
                    .get("revision")
                    .and_then(Value::as_str)
                    .is_some_and(|value| {
                        value.len() == 64
                            && value
                                .bytes()
                                .all(|byte| byte.is_ascii_digit() || matches!(byte, b'a'..=b'f'))
                    })
        })
}

fn object_string(object: Option<&Map<String, Value>>, key: &str) -> Option<String> {
    object?
        .get(key)?
        .as_str()
        .map(butler_core::public_text::trim_js_whitespace)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
}
