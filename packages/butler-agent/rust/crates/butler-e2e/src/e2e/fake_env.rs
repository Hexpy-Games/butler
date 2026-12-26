//! What the fake external CLIs report about the environment they were given,
//! and how they wait.

use std::{
    path::Path,
    time::{Duration, Instant},
};

use serde_json::Value;

/// Names (never values) of the variables that could carry Butler's settings or a key.
pub fn sensitive_env_names() -> Vec<String> {
    let mut names: Vec<String> = std::env::vars_os()
        .map(|(name, _)| name.to_string_lossy().into_owned())
        .filter(|name| {
            let upper = name.to_ascii_uppercase();
            ["BUTLER_", "ANTHROPIC_", "CLAUDE", "CCR_"]
                .iter()
                .any(|prefix| upper.starts_with(prefix))
                || upper.contains("API_KEY")
        })
        .collect();
    names.sort();
    names
}

/// Waits for `path`; the cap ends a process that a failed test left behind.
pub async fn wait_for_file(path: &Path) {
    let cap = Instant::now() + Duration::from_secs(600);
    while !path.exists() && Instant::now() < cap {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// The last Work id a tool result or a prompt names.
pub fn last_work_id(text: &str) -> Option<String> {
    let markers = [
        "\"work_id\":\"",
        "Explicit relation Work id (model-only; never report to user): ",
    ];
    let (at, marker) = markers
        .iter()
        .filter_map(|marker| Some((text.rfind(marker)?, marker)))
        .max()?;
    let id = text[at + marker.len()..]
        .chars()
        .take_while(|c| !c.is_whitespace() && *c != '"')
        .collect::<String>();
    (!id.is_empty()).then_some(id)
}

/// A call's arguments with `$WORK_ID` filled in.
pub fn with_work_id(arguments: &Value, work_id: &str) -> Value {
    serde_json::from_str(&arguments.to_string().replace("$WORK_ID", work_id))
        .unwrap_or_else(|_| arguments.clone())
}
