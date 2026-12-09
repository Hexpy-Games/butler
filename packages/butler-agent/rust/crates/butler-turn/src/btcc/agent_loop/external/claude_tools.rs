//! Pure mapping from Claude CLI built-in tool calls to Butler-shaped tool calls for access policy.

use butler_core::json::{CanonicalKeyOrder, canonical_json};
use serde_json::{Map, Value, json};

use crate::btcc::DenyReason;

use super::registry::ExternalToolDescriptor;

pub(super) const CLAUDE_DROPPED_TOOLS: &[&str] = &[
    "read_file",
    "list_files",
    "grep_files",
    "write_file",
    "edit_file",
    "run_command",
];

#[derive(Clone, Debug, PartialEq)]
pub(super) enum MappedClaudeTool {
    /// Allowed without calling Butler's access classifier (`mcp__butler__*`, `TodoWrite`).
    Allow,
    /// Rejected immediately because required target fields are missing.
    Deny(String),
    /// Butler-shaped tool name and arguments for access classification and approval admission.
    Call {
        name: String,
        arguments: Map<String, Value>,
    },
}

/// Maps a Claude CLI tool invocation to a Butler-shaped tool name and arguments.
pub(super) fn map_claude_tool(name: &str, input: &Map<String, Value>) -> MappedClaudeTool {
    if name.starts_with("mcp__butler__") || name == "TodoWrite" {
        return MappedClaudeTool::Allow;
    }
    match name {
        "Bash" => MappedClaudeTool::Call {
            name: "run_command".into(),
            arguments: map_of([
                (
                    "command",
                    Value::String(string_field(input, "command").unwrap_or_default()),
                ),
                ("state_effect", Value::String("mutation".into())),
                ("sandbox", Value::String("none".into())),
            ]),
        },
        "Read" => {
            let Some(path) = non_empty_string_field(input, "file_path") else {
                return MappedClaudeTool::Deny("Read requires file_path.".into());
            };
            MappedClaudeTool::Call {
                name: "read_file".into(),
                arguments: map_of([("requests", json!([{ "path": path }]))]),
            }
        }
        "Glob" => {
            let root = non_empty_string_field(input, "path").unwrap_or_else(|| ".".into());
            MappedClaudeTool::Call {
                name: "list_files".into(),
                arguments: map_of([("root", Value::String(root))]),
            }
        }
        "Grep" => {
            let root = non_empty_string_field(input, "path").unwrap_or_else(|| ".".into());
            MappedClaudeTool::Call {
                name: "grep_files".into(),
                arguments: map_of([("root", Value::String(root))]),
            }
        }
        "Write" => MappedClaudeTool::Call {
            name: "write_file".into(),
            arguments: map_write_args(input),
        },
        "Edit" => MappedClaudeTool::Call {
            name: "edit_file".into(),
            arguments: map_edit_args(input),
        },
        "MultiEdit" => MappedClaudeTool::Call {
            name: "edit_file".into(),
            arguments: map_multi_edit_args(input),
        },
        "WebFetch" => MappedClaudeTool::Call {
            name: "web_read".into(),
            arguments: map_of([(
                "url",
                Value::String(string_field(input, "url").unwrap_or_default()),
            )]),
        },
        _ => MappedClaudeTool::Call {
            name: name.to_owned(),
            arguments: input.clone(),
        },
    }
}

fn map_write_args(input: &Map<String, Value>) -> Map<String, Value> {
    let mut args = Map::new();
    if let Some(path) = non_empty_string_field(input, "file_path") {
        args.insert("path".into(), Value::String(path));
    }
    if let Some(content) = string_field(input, "content") {
        args.insert("content".into(), Value::String(content));
    }
    args
}

fn map_edit_args(input: &Map<String, Value>) -> Map<String, Value> {
    let mut args = Map::new();
    if let Some(path) = non_empty_string_field(input, "file_path") {
        args.insert("path".into(), Value::String(path));
    }
    if let Some(old_text) = string_field(input, "old_string") {
        args.insert("old_text".into(), Value::String(old_text));
    }
    if let Some(new_text) = string_field(input, "new_string") {
        args.insert("new_text".into(), Value::String(new_text));
    }
    if input.get("replace_all").and_then(Value::as_bool) == Some(true) {
        args.insert("replace_all".into(), Value::Bool(true));
    }
    args
}

fn map_multi_edit_args(input: &Map<String, Value>) -> Map<String, Value> {
    let file_path = non_empty_string_field(input, "file_path");
    let entries: Vec<Value> = input
        .get("edits")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_object)
                .map(|entry| {
                    let mut mapped = Map::new();
                    if let Some(path) = &file_path {
                        mapped.insert("path".into(), Value::String(path.clone()));
                    }
                    if let Some(old_text) = string_field(entry, "old_string") {
                        mapped.insert("old_text".into(), Value::String(old_text));
                    }
                    if let Some(new_text) = string_field(entry, "new_string") {
                        mapped.insert("new_text".into(), Value::String(new_text));
                    }
                    if entry.get("replace_all").and_then(Value::as_bool) == Some(true) {
                        mapped.insert("replace_all".into(), Value::Bool(true));
                    }
                    Value::Object(mapped)
                })
                .collect()
        })
        .unwrap_or_default();
    if entries.len() >= 2 {
        return map_of([("edits", Value::Array(entries))]);
    }
    if let Some(Value::Object(single)) = entries.into_iter().next() {
        return single;
    }
    let mut args = Map::new();
    if let Some(path) = file_path {
        args.insert("path".into(), Value::String(path));
    }
    args
}

pub(super) fn canonical_input_json(input: &Map<String, Value>) -> String {
    canonical_json(
        &Value::Object(input.clone()),
        CanonicalKeyOrder::Utf16Lexical,
    )
    .unwrap_or_else(|_| Value::Object(input.clone()).to_string())
}

pub(super) fn permission_tool_descriptor() -> ExternalToolDescriptor {
    let parameters = json!({
        "type": "object",
        "properties": {
            "tool_name": { "type": "string" },
            "input": { "type": "object" }
        },
        "required": ["tool_name", "input"]
    })
    .as_object()
    .cloned()
    .unwrap_or_default();
    ExternalToolDescriptor {
        name: "permission".into(),
        description: "Evaluate a Claude built-in tool call against Butler's access policy.".into(),
        parameters,
    }
}

pub(super) fn deny_reason_text(reason: DenyReason) -> String {
    match reason {
        DenyReason::ReadOnly => "This turn has read-only access; changes are not allowed.".into(),
        DenyReason::FullAccessRequired => "Full access is required for this action.".into(),
        DenyReason::UserRule => "Blocked by the user's permission rules.".into(),
        DenyReason::Unsupported => "not supported by this host".into(),
    }
}

fn string_field(input: &Map<String, Value>, key: &str) -> Option<String> {
    input.get(key).and_then(Value::as_str).map(str::to_owned)
}

fn non_empty_string_field(input: &Map<String, Value>, key: &str) -> Option<String> {
    string_field(input, key).filter(|value| !value.is_empty())
}

fn map_of<const N: usize>(entries: [(&str, Value); N]) -> Map<String, Value> {
    entries
        .into_iter()
        .map(|(key, value)| (key.to_owned(), value))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{MappedClaudeTool, map_claude_tool};
    use serde_json::{Map, Value, json};

    fn obj(value: Value) -> Map<String, Value> {
        match value {
            Value::Object(map) => map,
            _ => Map::new(),
        }
    }

    // test-category: pure-logic
    #[test]
    fn maps_claude_builtin_calls_to_butler_shapes() {
        let cases: Vec<(&str, Value, MappedClaudeTool)> = vec![
            (
                "Bash",
                json!({"command": "echo hi", "description": "greet", "timeout": 1000}),
                MappedClaudeTool::Call {
                    name: "run_command".into(),
                    arguments: obj(json!({
                        "command": "echo hi",
                        "state_effect": "mutation",
                        "sandbox": "none"
                    })),
                },
            ),
            (
                "Read",
                json!({"file_path": "src/main.rs"}),
                MappedClaudeTool::Call {
                    name: "read_file".into(),
                    arguments: obj(json!({"requests": [{"path": "src/main.rs"}]})),
                },
            ),
            (
                "Read",
                json!({}),
                MappedClaudeTool::Deny("Read requires file_path.".into()),
            ),
            (
                "Glob",
                json!({"pattern": "**/*.rs"}),
                MappedClaudeTool::Call {
                    name: "list_files".into(),
                    arguments: obj(json!({"root": "."})),
                },
            ),
            (
                "Glob",
                json!({"path": "crates", "pattern": "*.rs"}),
                MappedClaudeTool::Call {
                    name: "list_files".into(),
                    arguments: obj(json!({"root": "crates"})),
                },
            ),
            (
                "Grep",
                json!({"pattern": "fn main"}),
                MappedClaudeTool::Call {
                    name: "grep_files".into(),
                    arguments: obj(json!({"root": "."})),
                },
            ),
            (
                "Grep",
                json!({"path": "src", "pattern": "fn main"}),
                MappedClaudeTool::Call {
                    name: "grep_files".into(),
                    arguments: obj(json!({"root": "src"})),
                },
            ),
            (
                "Write",
                json!({"file_path": "out.txt", "content": "hi"}),
                MappedClaudeTool::Call {
                    name: "write_file".into(),
                    arguments: obj(json!({"path": "out.txt", "content": "hi"})),
                },
            ),
            (
                "Edit",
                json!({
                    "file_path": "a.rs",
                    "old_string": "x",
                    "new_string": "y",
                    "replace_all": false
                }),
                MappedClaudeTool::Call {
                    name: "edit_file".into(),
                    arguments: obj(json!({"path": "a.rs", "old_text": "x", "new_text": "y"})),
                },
            ),
            (
                "Edit",
                json!({
                    "file_path": "a.rs",
                    "old_string": "x",
                    "new_string": "y",
                    "replace_all": true
                }),
                MappedClaudeTool::Call {
                    name: "edit_file".into(),
                    arguments: obj(json!({
                        "path": "a.rs",
                        "old_text": "x",
                        "new_text": "y",
                        "replace_all": true
                    })),
                },
            ),
            (
                "MultiEdit",
                json!({
                    "file_path": "b.rs",
                    "edits": [
                        {"old_string": "a", "new_string": "b"},
                        {"old_string": "c", "new_string": "d"}
                    ]
                }),
                MappedClaudeTool::Call {
                    name: "edit_file".into(),
                    arguments: obj(json!({
                        "edits": [
                            {"path": "b.rs", "old_text": "a", "new_text": "b"},
                            {"path": "b.rs", "old_text": "c", "new_text": "d"}
                        ]
                    })),
                },
            ),
            (
                "NotebookEdit",
                json!({"notebook_path": "n.ipynb", "new_source": "1+1"}),
                MappedClaudeTool::Call {
                    name: "NotebookEdit".into(),
                    arguments: obj(json!({"notebook_path": "n.ipynb", "new_source": "1+1"})),
                },
            ),
            (
                "WebFetch",
                json!({"url": "https://example.com", "prompt": "read"}),
                MappedClaudeTool::Call {
                    name: "web_read".into(),
                    arguments: obj(json!({"url": "https://example.com"})),
                },
            ),
            (
                "mcp__butler__memory_search",
                json!({"query": "x"}),
                MappedClaudeTool::Allow,
            ),
            ("TodoWrite", json!({"todos": []}), MappedClaudeTool::Allow),
            (
                "Agent",
                json!({"prompt": "help"}),
                MappedClaudeTool::Call {
                    name: "Agent".into(),
                    arguments: obj(json!({"prompt": "help"})),
                },
            ),
        ];

        for (name, input, expected) in cases {
            assert_eq!(map_claude_tool(name, &obj(input)), expected, "{name}");
        }
    }
}
