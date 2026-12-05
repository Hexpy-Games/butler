//! Where a suggestion goes: only places the model was shown.
use super::types::Route;
use serde_json::Value;
use std::collections::HashSet;

/// Ids of the conversations, groups and projects in the suggestion context.
pub(super) struct Places {
    chats: HashSet<String>,
    groups: HashSet<String>,
    projects: HashSet<String>,
}
impl Places {
    pub(super) fn from_context(context: &Value) -> Self {
        let ids = |key: &str| {
            context[key]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|item| item["id"].as_str().map(str::to_owned))
                .collect()
        };
        Self {
            chats: ids("conversations"),
            groups: ids("groups"),
            projects: ids("projects"),
        }
    }
    /// Keeps only offered ids; a route left without the id it needs is `here`.
    pub(super) fn resolve(&self, route: Option<Route>) -> Route {
        let Some(route) = route else {
            return Route::default();
        };
        let known = |set: &HashSet<String>| route.id.clone().filter(|id| set.contains(id));
        let with = |to: &str, id: Option<String>| {
            id.map_or_else(Route::default, |id| Route {
                to: to.into(),
                id: Some(id),
            })
        };
        match route.to.as_str() {
            "chat" => with("chat", known(&self.chats)),
            "project" => with("project", known(&self.projects)),
            "new_chat" => Route {
                to: "new_chat".into(),
                id: known(&self.groups),
            },
            _ => Route::default(),
        }
    }
}
