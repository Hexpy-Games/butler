//! Exact operation facts shown only to the person deciding the request.
use super::ApprovalFacts;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApprovalOperation {
    pub tool: String,
    pub access: String,
    pub targets: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rule_prefixes: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub read_folders: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub write_folders: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command_folders: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permission_rule: Option<PermissionRuleOperation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allow_conversation: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allow_site: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    /// In-memory desktop media binding, never a display target.
    pub browser_tab: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub browser_mode: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub browser_steps: Vec<BrowserApprovalStep>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sign_in_step: Option<String>,
    /// Why `browser_wait_for_user` hands the tab to the user.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wait_reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<ImageApprovalOperation>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PermissionRuleOperation {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub effect: String,
    pub kind: String,
    pub scope: String,
    pub reason: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub access: Option<std::collections::BTreeMap<String, String>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImageApprovalOperation {
    pub action: String,
    pub model: String,
    pub model_ref: String,
    /// None when the request names no size and the model applies its own.
    pub size: Option<String>,
    /// None when the model has no quality.
    pub quality: Option<String>,
    /// None when the request sends no background.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<String>,
    pub images: Vec<String>,
    pub mask: Option<String>,
    pub prompt: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrowserApprovalStep {
    pub action: String,
    pub role: String,
    pub name: String,
    pub frame: String,
    pub value_preview: Option<String>,
    pub addons: Vec<String>,
}

pub(in crate::btcc::authority) fn exact_operation(facts: ApprovalFacts<'_>) -> ApprovalOperation {
    let input = facts.input;
    if let Some(operation) = signed_in_operation(&facts).or_else(|| pay_operation(&facts)) {
        return operation;
    }
    let page_dialog = facts.input.get("dialog").is_some() && builds_page_dialog(facts.capability);
    if matches!(facts.capability, "browser_act" | "browser_open") || page_dialog {
        return browser_operation(facts);
    }
    if facts.capability == "browser_wait_for_user" {
        return wait_operation(&facts);
    }
    let command = input["command"].as_str().map(str::to_owned);
    let paths = match facts.capability {
        "propose_permission_rule" => input["pattern"].as_str().into_iter().collect(),
        "read_file" => paths(input, "requests"),
        "write_file" | "edit_file" => {
            if input["edits"].is_array() {
                paths(input, "edits")
            } else {
                input["path"].as_str().into_iter().collect()
            }
        }
        "list_files" | "grep_files" => vec![input["root"].as_str().unwrap_or(".")],
        "run_command" | "run_command_remote_observation" => {
            vec![input["cwd"].as_str().unwrap_or(".")]
        }
        _ => Vec::new(),
    };
    let targets = display_targets(&facts, paths);
    let read_only = matches!(
        facts.capability,
        "read_file" | "list_files" | "grep_files" | "browser_read" | "web_read" | "web_search"
    ) || facts.capability == "run_command"
        && input.as_object().is_some_and(|arguments| {
            matches!(
                crate::btcc::access::CapabilityKind::of_call("run_command", arguments, false),
                crate::btcc::access::CapabilityKind::CommandObservation { .. }
            )
        });
    ApprovalOperation {
        tool: facts.capability.into(),
        access: if read_only { "read_only" } else { "change" }.into(),
        targets,
        rule_prefixes: command
            .as_deref()
            .filter(|_| facts.capability == "run_command")
            .map(crate::btcc::access::rules::rule_prefix_of)
            .filter(|prefix| !prefix.is_empty())
            .map(|prefix| vec![prefix]),
        read_folders: None,
        write_folders: None,
        command_folders: None,
        permission_rule: (facts.capability == "propose_permission_rule")
            .then(|| serde_json::from_value(input.clone()).ok())
            .flatten(),
        command,
        // R5 web requests are never covered by a standing permission.
        allow_conversation: matches!(
            facts.capability,
            "web_read" | "web_search" | "generate_image" | "edit_image" | "propose_permission_rule"
        )
        .then_some(false),
        allow_site: facts.input["allow_site"].as_str().map(str::to_owned),
        browser_tab: None,
        browser_mode: None,
        browser_steps: Vec::new(),
        sign_in_step: None,
        wait_reason: None,
        image: image_operation(&facts),
    }
}

fn display_targets(facts: &ApprovalFacts<'_>, paths: Vec<&str>) -> Vec<String> {
    if facts.capability == "manage_conversation_sessions" {
        return conversation_targets(facts.input);
    }
    if facts.capability == "propose_permission_rule" {
        paths.into_iter().map(str::to_owned).collect()
    } else if paths.is_empty() {
        vec![facts.target.to_owned()]
    } else {
        paths
            .into_iter()
            .map(
                |path| match super::inside_workspace(path, facts.workspace) {
                    Some(relative) if relative.is_empty() => {
                        super::workspace_label(facts.workspace)
                    }
                    Some(relative) => relative,
                    None => super::absolute_target(path, facts.workspace),
                },
            )
            .collect()
    }
}

/// Every conversation the action changes, named as the App names it.
fn conversation_targets(input: &Value) -> Vec<String> {
    let text = |value: &Value| value.as_str().unwrap_or("").to_owned();
    input["chats"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|chat| {
            let mut title = text(&chat["title"]);
            if input["action"] != "rename"
                && let Some(previous) = chat["previous_title"].as_str()
            {
                title = format!("{title} ({previous})");
            }
            match input["action"].as_str() {
                Some("rename") => format!("{title} → {}", text(&input["title"])),
                Some("move") if input["project_name"].is_string() => {
                    format!("{title} → {}", text(&input["project_name"]))
                }
                _ => title,
            }
        })
        .collect()
}

fn image_operation(facts: &ApprovalFacts<'_>) -> Option<ImageApprovalOperation> {
    if !matches!(facts.capability, "generate_image" | "edit_image") {
        return None;
    }
    serde_json::from_value(facts.input.clone()).ok()
}

fn paths<'a>(input: &'a Value, key: &str) -> Vec<&'a str> {
    input[key]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|entry| entry["path"].as_str())
        .collect()
}

/// The calls whose page-dialog input Butler builds (`browser/dialog.rs`).
fn builds_page_dialog(capability: &str) -> bool {
    matches!(
        capability,
        "browser_open"
            | "browser_observe"
            | "browser_close"
            | "browser_act"
            | "browser_selection"
            | "browser_screenshot"
            | "image_collect"
    )
}

fn browser_operation(facts: ApprovalFacts<'_>) -> ApprovalOperation {
    let site = facts.input["merchant_site"].as_str().unwrap_or_else(|| {
        facts
            .target
            .strip_prefix("browser:signed_out:")
            .or_else(|| facts.target.strip_prefix("browser:signed_in:"))
            .unwrap_or(facts.target)
    });
    let mut targets = vec![site.to_owned()];
    targets.extend(
        facts.input["urls"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_owned),
    );
    targets.dedup();
    let browser_steps = browser_steps(facts.input);
    if let Some(dialog) = facts.input.get("dialog") {
        targets.push(format!(
            "{} · \"{}\"",
            dialog["type"].as_str().unwrap_or("dialog"),
            dialog["message"].as_str().unwrap_or("")
        ));
        if dialog["type"] == "prompt" {
            targets.push(format!(
                "→ \"{}\"",
                dialog["defaultPrompt"].as_str().unwrap_or("")
            ));
        }
    }
    let answers_dialog = facts.input.get("dialog").is_some();
    ApprovalOperation {
        tool: if answers_dialog {
            "browser_dialog"
        } else {
            facts.capability
        }
        .into(),
        access: if facts.capability == "browser_open" && !answers_dialog {
            "read_only"
        } else {
            "change"
        }
        .into(),
        targets,
        command: None,
        rule_prefixes: None,
        read_folders: None,
        write_folders: None,
        command_folders: None,
        permission_rule: None,
        allow_conversation: Some(facts.input["always_confirm"] != true),
        allow_site: facts.input["allow_site"].as_str().map(str::to_owned),
        browser_tab: facts.input["tab"].as_str().map(str::to_owned),
        browser_mode: facts.input["mode"].as_str().map(str::to_owned),
        browser_steps,
        sign_in_step: None,
        wait_reason: None,
        image: None,
    }
}

fn browser_steps(input: &Value) -> Vec<BrowserApprovalStep> {
    input["resolved_steps"]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
        .map(|(index, step)| {
            let hit = &step["hit"];
            let declared = input
                .get("steps")
                .and_then(|steps| steps.get(index))
                .unwrap_or(&Value::Null);
            BrowserApprovalStep {
                action: step["action"]
                    .as_str()
                    .or_else(|| declared["action"].as_str())
                    .unwrap_or("")
                    .into(),
                role: hit["role"].as_str().unwrap_or("").into(),
                name: hit["name"].as_str().unwrap_or("").into(),
                frame: hit["frame"].as_str().unwrap_or("").into(),
                value_preview: step["value_preview"]
                    .as_str()
                    .or_else(|| declared["value"].as_str())
                    .map(str::to_owned),
                addons: step["addons"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect(),
            }
        })
        .collect()
}

/// Signed-in site grants, sign-in fills and the sign-in hand-back wait: one
/// exact card each, never a standing conversation permission.
fn signed_in_operation(facts: &ApprovalFacts<'_>) -> Option<ApprovalOperation> {
    let input = facts.input;
    let text = |value: &Value| value.as_str().unwrap_or("").to_owned();
    let (tool, access, targets) = if let Some(grant) = input.get("grant") {
        ("browser_site_access", "change", vec![text(&grant["site"])])
    } else if let Some(sign_in) = input.get("sign_in") {
        let target = format!(
            "{} · {}",
            text(&sign_in["site"]),
            text(&sign_in["username"])
        );
        ("browser_sign_in", "change", vec![target])
    } else if facts.capability == "browser_sign_in" && input.get("wait").is_some() {
        let targets = vec![text(input.pointer("/wait/site").unwrap_or(&Value::Null))];
        ("browser_sign_in_wait", "read_only", targets)
    } else {
        return None;
    };
    Some(ApprovalOperation {
        tool: tool.into(),
        access: access.into(),
        targets,
        command: None,
        rule_prefixes: None,
        read_folders: None,
        write_folders: None,
        command_folders: None,
        permission_rule: None,
        allow_conversation: Some(false),
        allow_site: facts.input["allow_site"].as_str().map(str::to_owned),
        browser_tab: facts.input["tab"].as_str().map(str::to_owned),
        browser_mode: (access == "change").then(|| "signed_in".into()),
        sign_in_step: (tool == "browser_sign_in_wait")
            .then(|| text(input.pointer("/wait/reason").unwrap_or(&Value::Null))),
        wait_reason: None,
        image: None,
        browser_steps: Vec::new(),
    })
}

/// Saved card and autofill fills: the merchant origin (with the amount when
/// the page shows one), the item by nickname and last four, and any payment
/// window origin; the hand-back wait names the site and the step. One exact
/// card each, never a standing conversation permission.
fn pay_operation(facts: &ApprovalFacts<'_>) -> Option<ApprovalOperation> {
    if !matches!(
        facts.capability,
        "browser_pay_fill" | "browser_autofill_fill"
    ) {
        return None;
    }
    let input = facts.input;
    let text = |value: &Value| value.as_str().unwrap_or("").to_owned();
    let (tool, access, targets, wait_reason) = if let Some(pay) = input.get("pay") {
        let merchant = text(&pay["merchant"]);
        let mut place = merchant.clone();
        if let Some(amount) = pay["amount"].as_str().filter(|a| !a.is_empty()) {
            place = format!("{place} · {amount}");
        }
        let mut targets = vec![place, text(&pay["label"])];
        let windows =
            std::iter::once(&pay["top"]).chain(pay["frames"].as_array().into_iter().flatten());
        for origin in windows.filter_map(Value::as_str) {
            if origin != merchant && !targets.iter().any(|t| t == origin) && targets.len() < 5 {
                targets.push(origin.to_owned());
            }
        }
        if let Some(fields) = pay["fields"].as_array() {
            targets.push(
                fields
                    .iter()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join(", "),
            );
        }
        (facts.capability, "change", targets, None)
    } else if input.get("wait").is_some() {
        let site = text(input.pointer("/wait/site").unwrap_or(&Value::Null));
        let reason = text(input.pointer("/wait/reason").unwrap_or(&Value::Null));
        ("browser_pay_wait", "read_only", vec![site], Some(reason))
    } else {
        return None;
    };
    Some(ApprovalOperation {
        tool: tool.into(),
        access: access.into(),
        targets,
        command: None,
        rule_prefixes: None,
        read_folders: None,
        write_folders: None,
        command_folders: None,
        permission_rule: None,
        allow_conversation: Some(false),
        allow_site: facts.input["allow_site"].as_str().map(str::to_owned),
        browser_tab: facts.input["tab"].as_str().map(str::to_owned),
        browser_mode: None,
        browser_steps: Vec::new(),
        sign_in_step: None,
        wait_reason,
        image: None,
    })
}

/// `browser_wait_for_user`: the site and why, never the tab id; the
/// hand-back matches the request's stored target.
fn wait_operation(facts: &ApprovalFacts<'_>) -> ApprovalOperation {
    let input = facts.input;
    let site = input.pointer("/wait/site").and_then(Value::as_str);
    ApprovalOperation {
        tool: facts.capability.into(),
        access: "read_only".into(),
        targets: site
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .into_iter()
            .collect(),
        command: None,
        rule_prefixes: None,
        read_folders: None,
        write_folders: None,
        command_folders: None,
        permission_rule: None,
        allow_conversation: Some(false),
        allow_site: facts.input["allow_site"].as_str().map(str::to_owned),
        browser_tab: facts.input["tab"].as_str().map(str::to_owned),
        browser_mode: None,
        browser_steps: Vec::new(),
        sign_in_step: None,
        image: None,
        wait_reason: input
            .pointer("/wait/reason")
            .and_then(Value::as_str)
            .map(str::to_owned),
    }
}
