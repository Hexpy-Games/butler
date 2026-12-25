//! What the fake claude reports about its environment, and how it waits.

use std::{
    path::Path,
    time::{Duration, Instant},
};

use serde_json::{Value, json};

/// The variables Butler sets for a turn: its own values, never a key or token.
const TURN_ENV: [&str; 5] = [
    "CLAUDE_CODE_DISABLE_AUTO_MEMORY",
    "CLAUDE_CODE_DISABLE_FILE_MENTIONS",
    "CLAUDE_CODE_PLUGIN_DIRS",
    "CLAUDE_CODE_SAFE_MODE",
    "CLAUDE_CODE_SIMPLE",
];

/// The turn variables that are set, with their values.
pub(super) fn turn_values() -> Value {
    TURN_ENV
        .iter()
        .filter_map(|name| Some(((*name).to_owned(), json!(std::env::var(name).ok()?))))
        .collect::<serde_json::Map<_, _>>()
        .into()
}

/// Which of the network variables arrived, by name.
pub(super) fn kept_names() -> Vec<&'static str> {
    ["HTTPS_PROXY", "NODE_EXTRA_CA_CERTS"]
        .into_iter()
        .filter(|name| std::env::var_os(name).is_some())
        .collect()
}

/// Waits for `path`; the cap ends a process that a failed test left behind.
pub(super) async fn wait_for_file(path: &Path) {
    let cap = Instant::now() + Duration::from_secs(600);
    while !path.exists() && Instant::now() < cap {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}
