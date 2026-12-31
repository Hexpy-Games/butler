use super::GuidedTools;
use crate::host::guided::tools::browser::reached;
use butler_core::json::JsonDocument;
use butler_runtime::web_access::address_key;
use butler_turn::btcc::{ToolExecutionError, web_read_carries_data};
use serde_json::Value;
use std::collections::HashSet;

/// The sessions whose results this turn was handed, and their found addresses once read.
#[derive(Default)]
pub(in crate::host::guided) struct HandedIn {
    sessions: Vec<String>,
    found: Option<HashSet<String>>,
}

impl HandedIn {
    pub(in crate::host::guided) fn new(sessions: Option<Vec<String>>) -> Self {
        Self {
            sessions: sessions.unwrap_or_default(),
            found: None,
        }
    }
}

impl GuidedTools {
    /// A delegation tool returned a finished result that came from outside reading:
    /// the calls of this turn's own session and below become address sources.
    pub(in crate::host::guided::tools) fn hand_in_own(&self) {
        let mut handed = self.handed.lock();
        if !handed.sessions.contains(&self.binding.source_session_id) {
            handed.sessions.push(self.binding.source_session_id.clone());
        }
        handed.found = None;
    }

    /// Reopening an address that a source requested or found sends nothing new.
    pub(in crate::host::guided::tools) async fn find_handed_in(
        &self,
        url: &str,
    ) -> Result<(), ToolExecutionError> {
        if self.web_session.discovered(url) || !web_read_carries_data(url, false) {
            return Ok(());
        }
        let key = address_key(url);
        loop {
            let sessions = {
                let handed = self.handed.lock();
                if handed.sessions.is_empty() {
                    return Ok(());
                }
                if let Some(found) = &handed.found {
                    if found.contains(&key) {
                        self.web_session.discover(url);
                    }
                    return Ok(());
                }
                handed.sessions.clone()
            };
            let mut found = HashSet::new();
            for session in &sessions {
                let calls = self
                    .subsessions
                    .outside_calls(session.clone())
                    .await
                    .map_err(ToolExecutionError::Integrity)?;
                for (name, arguments, json) in calls {
                    found.extend(
                        addresses(&name, &arguments, json)
                            .iter()
                            .map(|url| address_key(url)),
                    );
                }
            }
            let mut handed = self.handed.lock();
            if handed.sessions == sessions {
                if found.contains(&key) {
                    self.web_session.discover(url);
                }
                handed.found = Some(found);
                return Ok(());
            }
        }
    }
}

fn addresses(name: &str, arguments: &str, json: String) -> Vec<String> {
    if name.starts_with("browser_") && name != "browser_read" {
        let Ok(output) = JsonDocument::from_encoded(json) else {
            return Vec::new();
        };
        let mut urls = reached::urls(&output);
        if name == "browser_open"
            && output
                .field("status")
                .ok()
                .flatten()
                .and_then(|status| serde_json::from_str::<String>(status).ok())
                .as_deref()
                == Some("ok")
            && let Ok(arguments) = serde_json::from_str::<Value>(arguments)
            && let Some(url) = arguments["url"].as_str()
            && (url.starts_with("http://") || url.starts_with("https://"))
        {
            urls.push(url.to_owned());
        }
        return urls;
    }
    let Ok(result) = serde_json::from_str::<Value>(&json) else {
        return Vec::new();
    };
    let urls: Vec<&Value> = match name {
        "web_search" => result["results"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|item| &item["url"])
            .collect(),
        "web_read" | "browser_read" if result["ok"] == true => {
            vec![
                &result["requested_url"],
                &result["final_url"],
                &result["source_url"],
            ]
        }
        _ => Vec::new(),
    };
    urls.into_iter()
        .filter_map(Value::as_str)
        .filter(|url| url.starts_with("http://") || url.starts_with("https://"))
        .map(str::to_owned)
        .collect()
}
