//! folder_access proposals: a rule per kind (read, write, command) for one folder.
use super::super::GuidedTools;
use super::{Prepared, invalid};
use butler_turn::btcc::{ToolExecutionError, file_ask_governs, folder_rule_kind};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::path::Path;

const CONFLICT: &str = "Commands can read and change files, so asking for reads or writes also asks for commands. Leave command out or set it to ask.";
const COMMAND_CONFLICT: &str = "Commands can change files, and an always-ask rule for reading or writing covers this folder, so a command allow rule can't be saved for it. Change that rule first: propose read or write allow with scope always for the folder it is on, or the user can remove it in Settings. Then propose the command allow again.";
const COMMAND_SKIPPED: &str = "Commands can change files, and an always-ask rule for reading or writing covered this folder when the user approved, so the command allow rule was not saved. Once no read or write always-ask rule covers the folder, propose the command allow again; the user can see the folder's rules in Settings.";

/// The non-empty access map, keys read/write/command, values allow/ask.
fn parse_access(value: Option<&Value>) -> Option<BTreeMap<String, String>> {
    let access = value?.as_object().filter(|access| !access.is_empty())?;
    access
        .iter()
        .map(|(key, value)| {
            let value = value.as_str().filter(|v| matches!(*v, "allow" | "ask"))?;
            folder_rule_kind(key, false).map(|_| (key.clone(), value.to_owned()))
        })
        .collect()
}

fn refused(code: &str, message: &str) -> Prepared {
    Prepared::Refused(json!({"ok":false,"error":{"code":code,"message":message}}))
}

pub(super) async fn prepare(
    owner: &GuidedTools,
    args: &Map<String, Value>,
    pattern: &str,
    scope: &str,
    reason: &str,
) -> Result<Prepared, ToolExecutionError> {
    let Some(mut access) = parse_access(args.get("access")) else {
        return Ok(Prepared::Refused(invalid("rule_shape_invalid")));
    };
    let is = |access: &BTreeMap<String, String>, key: &str, value: &str| {
        access.get(key).is_some_and(|v| v == value)
    };
    if is(&access, "read", "ask") || is(&access, "write", "ask") {
        if is(&access, "command", "allow") {
            return Ok(refused("rule_access_conflict", CONFLICT));
        }
        access.insert("command".into(), "ask".into());
    }
    let change = is(&access, "write", "allow") || is(&access, "command", "allow");
    let folder = match owner
        .allowed_folder(pattern.to_owned(), change)
        .await
        .map_err(ToolExecutionError::Integrity)?
    {
        Ok(path) => path.to_string_lossy().into_owned(),
        Err(refusal) => return Ok(Prepared::Refused(invalid(refusal.code()))),
    };
    if scope == "conversation" && ask_exists(owner, &access, &folder).await? {
        let message = format!(
            "An always-ask rule covers this kind in {pattern}. Propose scope always to replace it, or the user can remove it in Settings."
        );
        return Ok(refused("rule_ask_exists", &message));
    }
    if is(&access, "command", "allow") {
        let rules = owner
            .permission_rules()
            .await
            .map_err(ToolExecutionError::Integrity)?;
        if file_ask_governs(&rules.folder_entries, Path::new(&folder)) {
            return Ok(refused("rule_command_conflict", COMMAND_CONFLICT));
        }
    }
    if is(&access, "command", "allow") && !super::super::access::command_grants_apply(owner).await {
        let message = format!(
            "Command folder rules need Butler's command sandbox, which is off or unavailable on this computer, so a command allow rule can't be saved for {pattern}."
        );
        return Ok(refused("command_grant_unavailable", &message));
    }
    let input = json!({"kind":"folder_access","pattern":folder,"scope":scope,"reason":reason,"access":access});
    Ok(Prepared::Card {
        target: folder,
        input,
    })
}

/// The result of an approved folder_access proposal whose command allow is not
/// in force: an always-ask rule covered the folder when it was approved.
/// `None` when every proposed rule was saved.
pub(super) async fn resumed(
    owner: &GuidedTools,
    input: &Value,
) -> Result<Option<Value>, ToolExecutionError> {
    if input["kind"] != "folder_access" || input["access"]["command"] != "allow" {
        return Ok(None);
    }
    let folder = Path::new(input["pattern"].as_str().unwrap_or_default());
    let rules = owner
        .permission_rules()
        .await
        .map_err(ToolExecutionError::Integrity)?;
    if rules
        .command_folders
        .iter()
        .any(|saved| butler_platform::secure_fs::same_path(saved, folder))
    {
        return Ok(None);
    }
    let added: Vec<&String> = input["access"]
        .as_object()
        .into_iter()
        .flatten()
        .map(|(kind, _)| kind)
        .filter(|kind| *kind != "command")
        .collect();
    let error = json!({"code":"rule_command_conflict","message":COMMAND_SKIPPED});
    Ok(Some(if added.is_empty() {
        json!({"ok":false,"error":error})
    } else {
        json!({"ok":true,"status":"partly_added","added":added,"not_added":["command"],"error":error})
    }))
}

/// Whether a kind this proposal allows already has an ask at exactly `folder`.
async fn ask_exists(
    owner: &GuidedTools,
    access: &BTreeMap<String, String>,
    folder: &str,
) -> Result<bool, ToolExecutionError> {
    let rules = owner
        .permission_rules()
        .await
        .map_err(ToolExecutionError::Integrity)?;
    Ok(access
        .iter()
        .filter(|(_, value)| *value == "allow")
        .filter_map(|(key, _)| folder_rule_kind(key, false))
        .any(|kind| {
            rules.folder_entries.iter().any(|entry| {
                entry.ask
                    && entry.kind == kind
                    && butler_platform::secure_fs::same_path(&entry.folder, Path::new(folder))
            })
        }))
}
