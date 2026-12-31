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
    /// Use the child whose finished result was returned as an address source.
    pub(in crate::host::guided::tools) async fn hand_in_returned_child(
        &self,
        output: &JsonDocument,
    ) {
        let Ok(result) = output.read::<Value>() else {
            return;
        };
        let Some(relation) = result["relation_id"]
            .as_str()
            .or_else(|| result["prior_context"]["relation_id"].as_str())
        else {
            return;
        };
        let Ok(Some(session)) = self.subsessions.relation_child(relation.to_owned()).await else {
            return;
        };
        let mut handed = self.handed.lock();
        if !handed.sessions.contains(&session) {
            handed.sessions.push(session);
            handed.found = None;
        }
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
