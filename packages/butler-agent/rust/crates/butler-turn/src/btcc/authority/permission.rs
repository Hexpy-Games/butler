use serde_json::{Value, json};

use super::contracts::{
    AuthorityAdmissionInput, AuthorityError, AuthorityRecord, AuthorityResult,
    ConversationPermission, PermissionSource, PermissionTarget,
};
use super::identity::{canonical, digest};
use butler_core::tool_protocol::ToolName;

type KeyComparisons =
    std::cell::RefCell<std::collections::HashMap<(String, String), std::cmp::Ordering>>;

pub(super) fn for_admission(
    input: &AuthorityAdmissionInput,
    collation: &butler_core::locale::LocaleCollation,
) -> AuthorityResult<ConversationPermission> {
    permission(PermissionFacts {
        owner: &input.owner_session_id,
        workspace: &input.workspace_path,
        capability: &input.capability,
        target: &input.target,
        input: &input.normalized_input,
        title: input.public_action_title.as_deref(),
        executable: None,
        collation,
    })
}
pub(super) fn for_record(
    record: &AuthorityRecord,
    collation: &butler_core::locale::LocaleCollation,
) -> AuthorityResult<ConversationPermission> {
    let input: Value = serde_json::from_str(&record.normalized_input_json).map_err(|source| {
        AuthorityError::policy("authority_request_corrupt").with_source(source)
    })?;
    let title = if matches!(
        record.reason.as_str(),
        "Run one reviewed command" | "Apply one reviewed effect"
    ) {
        None
    } else {
        Some(record.reason.as_str())
    };
    permission(PermissionFacts {
        owner: &record.owner_session_id,
        workspace: &record.workspace_path,
        capability: &record.capability,
        target: &record.normalized_target,
        input: &input,
        title,
        executable: Some(&record.executable),
        collation,
    })
}

#[derive(Clone, Copy)]
struct PermissionFacts<'a> {
    owner: &'a str,
    workspace: &'a str,
    capability: &'a str,
    target: &'a str,
    // Passthrough: tool arguments/results/schemas, shaped by each tool.
    input: &'a Value,
    title: Option<&'a str>,
    executable: Option<&'a str>,
    collation: &'a butler_core::locale::LocaleCollation,
}

fn permission(facts: PermissionFacts<'_>) -> AuthorityResult<ConversationPermission> {
    let PermissionFacts {
        owner,
        workspace,
        capability,
        target: _,
        input,
        title,
        executable,
        collation: _,
    } = facts;
    let file_edit = matches!(
        ToolName::parse(capability),
        Some(ToolName::WriteFile | ToolName::EditFile)
    );
    let command = matches!(capability, "run_command" | "run_command_remote_observation");
    let (scope_key, grant_ref) = permission_identity(facts, file_edit, command)?;
    Ok(ConversationPermission {
        capability: capability.into(),
        target: butler_core::public_text::sanitize_public_delta(&permission_target(facts, command)),
        cwd: command.then(|| {
            input
                .get("cwd")
                .and_then(Value::as_str)
                .unwrap_or(workspace)
                .to_owned()
        }),
        grant_ref,
        owner_session_id: owner.to_owned(),
        workspace_path: workspace.to_owned(),
        scope_key,
        title: if file_edit {
            "동일한 파일 작업".into()
        } else {
            title
                .filter(|value| !value.is_empty())
                .unwrap_or(if command {
                    "동일한 명령 실행"
                } else {
                    "동일한 작업 실행"
                })
                .into()
        },
        description: if deletes_conversations(capability, input) {
            "이 대화에서 요청한 대화 삭제에 적용".into()
        } else {
            permission_description(file_edit, command, executable)
        },
        created_at: String::new(),
    })
}

fn deletes_conversations(capability: &str, input: &Value) -> bool {
    capability == ToolName::ManageConversationSessions.as_str() && input["action"] == "delete"
}

/// The site whose data grant answers this request: a navigation to one site,
/// or a browser_act batch that only types (no commit, no always-confirm step).
/// Commit grants keep browser_act's own key.
fn data_site<'a>(capability: &str, input: &'a Value) -> Option<&'a str> {
    let typing = capability == "browser_act"
        && input["always_confirm"] != true
        && input["commit"] != true
        && crate::btcc::types_text(&input["steps"]);
    (input["navigation"] == true || typing)
        .then(|| input["data_site"].as_str())
        .flatten()
}

fn permission_scope_key(
    facts: PermissionFacts<'_>,
    file_edit: bool,
    command: bool,
    comparisons: Option<&KeyComparisons>,
) -> AuthorityResult<String> {
    let PermissionFacts {
        capability,
        target,
        input,
        collation,
        ..
    } = facts;
    let scope = if deletes_conversations(capability, input) {
        // Allowing a delete covers later deletes asked from this conversation.
        json!({"kind":"session_delete","capability":capability})
    } else if let Some(site) = data_site(capability, input) {
        // Opening, reading and typing on a site share one grant; commits do not.
        json!({"kind":"browser_site","capability":"browser_site_data","target":site})
    } else if capability == "browser_act" && input["always_confirm"] != true {
        json!({"kind":"browser_site","capability":capability,"target":target})
    } else if file_edit {
        json!({"kind":"file_operation","capability":capability,"target":target,"input":input})
    } else if command {
        let mut scope = serde_json::Map::new();
        scope.insert("kind".into(), json!("command"));
        for (name, source) in [
            ("command", "command"),
            ("cwd", "cwd"),
            ("stateEffect", "state_effect"),
        ] {
            if let Some(value) = input.get(source) {
                scope.insert(name.into(), value.clone());
            }
        }
        Value::Object(scope)
    } else {
        json!({"kind":"effect","capability":capability,"target":target,"input":input})
    };
    let encoded = if let Some(comparisons) = comparisons {
        butler_core::json::stringify_sorted(&scope, &|a, b| {
            let mut cache = comparisons.borrow_mut();
            *cache
                .entry((a.into(), b.into()))
                .or_insert_with(|| collation.compare(a, b))
        })
        .map_err(|error| AuthorityError::policy(format!("authority_json: {error}")))?
    } else {
        canonical(&scope, collation)?
    };
    Ok(digest(&encoded))
}

fn permission_identity(
    facts: PermissionFacts<'_>,
    file_edit: bool,
    command: bool,
) -> AuthorityResult<(String, String)> {
    let PermissionFacts {
        owner,
        workspace,
        collation,
        ..
    } = facts;
    let scope_key = permission_scope_key(facts, file_edit, command, None)?;
    let grant_ref = format!(
        "permission-{}",
        &digest(&canonical(
            &json!([owner, workspace, scope_key]),
            collation
        )?)[..32]
    );
    Ok((scope_key, grant_ref))
}

pub(super) fn for_source(
    source: &PermissionSource<'_>,
    collation: &butler_core::locale::LocaleCollation,
    identities: &std::collections::HashMap<(&str, &str, &str), &str>,
    comparisons: &KeyComparisons,
) -> AuthorityResult<Option<PermissionTarget>> {
    let input: Value = serde_json::from_str(source.input_json)
        .map_err(|error| AuthorityError::policy("authority_request_corrupt").with_source(error))?;
    let facts = PermissionFacts {
        owner: source.owner,
        workspace: source.workspace,
        capability: source.capability,
        target: source.target,
        input: &input,
        title: None,
        executable: None,
        collation,
    };
    let file_edit = matches!(
        ToolName::parse(source.capability),
        Some(ToolName::WriteFile | ToolName::EditFile)
    );
    let command = matches!(
        source.capability,
        "run_command" | "run_command_remote_observation"
    );
    let scope_key = permission_scope_key(facts, file_edit, command, Some(comparisons))?;
    let Some(grant_ref) = identities.get(&(source.owner, source.workspace, scope_key.as_str()))
    else {
        return Ok(None);
    };
    let target =
        butler_core::public_text::sanitize_public_delta(&permission_target(facts, command));
    let cwd = command.then(|| {
        input
            .get("cwd")
            .and_then(Value::as_str)
            .unwrap_or(source.workspace)
            .to_owned()
    });
    Ok(Some(PermissionTarget {
        grant_ref: (*grant_ref).to_owned(),
        capability: source.capability.to_owned(),
        target,
        cwd,
    }))
}

fn permission_description(file_edit: bool, command: bool, executable: Option<&str>) -> String {
    if file_edit {
        "허용한 경로·입력에만 적용".into()
    } else if command {
        format!(
            "{} · 허용한 명령·작업 위치에만 적용",
            executable.unwrap_or("명령")
        )
    } else {
        "허용한 대상·입력에만 적용".into()
    }
}

fn permission_target(facts: PermissionFacts<'_>, command: bool) -> String {
    if let Some(site) = data_site(facts.capability, facts.input) {
        return site.into();
    }
    let keys: &[&str] = if command {
        &["command"]
    } else {
        &["path", "directory", "root"]
    };
    for key in keys {
        if let Some(value) = facts.input.get(key).and_then(Value::as_str) {
            return value.into();
        }
    }
    for key in ["requests", "edits"] {
        if let Some(items) = facts.input.get(key).and_then(Value::as_array) {
            let paths = items
                .iter()
                .filter_map(|item| item.get("path").and_then(Value::as_str))
                .collect::<Vec<_>>();
            if !paths.is_empty() {
                return paths.join("\n");
            }
        }
    }
    if facts.target.starts_with("observation:") {
        facts.workspace.into()
    } else {
        facts.target.into()
    }
}
