use std::collections::HashSet;

use crate::btcc::TurnOptions;

const MEMORY_TOOLS: &[&str] = &[
    "recall_memory",
    "query_memory",
    "read_conversation_context",
    "list_conversation_sessions",
    "read_conversation_session",
];

pub(super) fn apply(names: &mut HashSet<String>, options: &TurnOptions) {
    if !options.memory {
        names.retain(|name| !MEMORY_TOOLS.contains(&name.as_str()));
    }
    if let Some(tools) = &options.tools {
        names.retain(|name| tools.contains(name));
    }
}
