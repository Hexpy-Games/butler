//! Admission decisions and blocking target classification for guided tools.
use super::GuidedTools;
use butler_core::tool_protocol::ToolName;
use butler_turn::btcc::{
    AccessDecision, AccessMode, AccessRequest, ApprovalRisk, BtccError, CapabilityKind,
    CommandSandbox, DenyReason, GrantUse, ModelRoundToolCall, RuleVerdict, TargetScope,
    ToolExecutionError, apply_allow, command_access_risk, command_scope_unresolved,
    command_target_scope, decide, needs_scope, rule_verdict,
};
use butler_turn::workspace::{
    FolderRelation, FolderRoots, ScopeRoots, allowed_folder, classify_targets, read_grant_folders,
};
use serde_json::Value;
use std::path::{Path, PathBuf};

pub(super) async fn kind(
    owner: &GuidedTools,
    call: &ModelRoundToolCall,
) -> Result<CapabilityKind, BtccError> {
    if call.name == "run_command" {
        // The first probe spawns a helper and waits for it. Cache it from a
        // blocking worker before synchronous classification touches it.
        tokio::task::spawn_blocking(butler_platform::command_sandbox::capabilities)
            .await
            .map_err(|error| BtccError::relayed("sandbox_probe_failed", error.to_string()))?;
    }
    let mut kind = CapabilityKind::of_call(
        &call.name,
        &call.arguments,
        super::effect::is_managed_project_ledger_effect(&call.name),
    );
    if owner.access_mode() == AccessMode::Auto
        && matches!(
            kind,
            CapabilityKind::CommandMutation { .. }
                | CapabilityKind::CommandObservation { sandboxed: false }
        )
        && sandbox_enabled(owner).await != Some(true)
    {
        kind = CapabilityKind::CommandMutation {
            sandbox: butler_turn::btcc::CommandSandbox::Disabled,
        };
    }
    Ok(kind)
}

pub(super) async fn sandbox_enabled(owner: &GuidedTools) -> Option<bool> {
    let path = owner.monitoring.app_database_path.clone();
    butler_gateway::gateway::command_sandbox_enabled(path)
        .await
        .ok()
}

pub(super) async fn gated_kind(
    owner: &GuidedTools,
    call: &ModelRoundToolCall,
) -> Result<CapabilityKind, ToolExecutionError> {
    Ok(kind(owner, call)
        .await
        .map_err(ToolExecutionError::Integrity)?
        .gated_effect())
}

/// Keep the filesystem classification used for admission through execution.
pub(super) struct ClassifiedAccess {
    pub decision: AccessDecision,
    pub scope: TargetScope,
    /// The command would run with the user's access while its secret reads
    /// stay open; its fresh approval says so ([`unsandboxed`]).
    pub unsandboxed: bool,
    pub allowed_folders: Vec<PathBuf>,
    read_folders: Vec<PathBuf>,
}

impl ClassifiedAccess {
    pub(super) fn gate_input(&self, args: &Value) -> Value {
        let mut input = args.clone();
        if let Some(arguments) = input.as_object_mut() {
            arguments.remove("read_folders");
            if !self.read_folders.is_empty() {
                arguments.insert("read_folders".into(), serde_json::json!(self.read_folders));
            }
        }
        input
    }
}

pub(super) async fn decision(
    owner: &GuidedTools,
    call: &ModelRoundToolCall,
    args: &Value,
) -> Result<ClassifiedAccess, BtccError> {
    decision_for_kind(owner, call, args, kind(owner, call).await?).await
}
pub(super) async fn decision_for_kind(
    owner: &GuidedTools,
    call: &ModelRoundToolCall,
    args: &Value,
    kind: CapabilityKind,
) -> Result<ClassifiedAccess, BtccError> {
    let mode = &owner.access_mode();
    let command =
        (call.name == ToolName::RunCommand).then(|| args["command"].as_str().unwrap_or(""));
    let classify = needs_scope(mode, kind);
    let rules = if command.is_some() || classify {
        owner.permission_rules().await?
    } else {
        Default::default()
    };
    let verdict = command.map_or(RuleVerdict::NoRule, |line| {
        rule_verdict(line, &rules.commands)
    });
    if verdict == RuleVerdict::Deny {
        return Ok(ClassifiedAccess {
            decision: AccessDecision::Deny(DenyReason::UserRule),
            scope: TargetScope::NoTarget,
            unsandboxed: false,
            allowed_folders: Vec::new(),
            read_folders: Vec::new(),
        });
    }
    let (scope, allowed_folders, read_folders) =
        if classify || command.is_some() && verdict == RuleVerdict::Allow {
            let mut folders = rules.folders;
            if matches!(
                kind,
                CapabilityKind::FileRead | CapabilityKind::CommandObservation { .. }
            ) {
                folders.extend(rules.read_folders);
            }
            target_scope(owner, call, args, kind, folders).await?
        } else {
            (TargetScope::NoTarget, Vec::new(), Vec::new())
        };
    let mut decision = decide(
        mode,
        AccessRequest {
            kind,
            risk: if call.name == "run_command" {
                command_access_risk(args["command"].as_str().unwrap_or(""))
            } else {
                ApprovalRisk::Medium
            },
            scope,
            taint: owner.taint(),
        },
    );
    if matches!(
        call.name.as_str(),
        "create_automation" | "update_automation"
    ) && owner.taint() == butler_turn::btcc::TurnTaint::External
        && ["browser_signin", "browser_payment"]
            .iter()
            .any(|key| args[*key] == true)
        && !matches!(decision, AccessDecision::Deny(_))
    {
        decision = AccessDecision::Ask(GrantUse::Ignore);
    }
    let unsandboxed = call.name == ToolName::RunCommand && unsandboxed(mode, kind, decision, args);
    Ok(ClassifiedAccess {
        decision: if unsandboxed {
            AccessDecision::Ask(GrantUse::Ignore)
        } else {
            apply_allow(decision, verdict, scope)
        },
        scope,
        unsandboxed,
        allowed_folders,
        read_folders: if unsandboxed {
            Vec::new()
        } else {
            read_folders
        },
    })
}

/// The approval card reason of an [`unsandboxed`] command.
pub(super) const UNSANDBOXED_REASON: &str = "authority.unsandboxedReason";

/// Whether a command would run with the user's access while the kernel
/// leaves Butler's secrets and credential stores readable: it opted out with
/// `sandbox: "none"`, or this host cannot deny those reads and the lexical
/// guard cannot resolve what the command names. It then always asks, with a
/// card that says so, and a standing permission never covers it. Full
/// Access stays best-effort by the owner's choice.
fn unsandboxed(
    mode: &AccessMode,
    kind: CapabilityKind,
    decision: AccessDecision,
    args: &Value,
) -> bool {
    if *mode == AccessMode::FullAccess || matches!(decision, AccessDecision::Deny(_)) {
        return false;
    }
    let uncontained = match kind {
        CapabilityKind::CommandObservation { sandboxed: false } => mode.reviews_effects(),
        // A read that asks runs with the user's access where contained reads are scoped.
        CapabilityKind::CommandObservation { sandboxed: true } => {
            butler_platform::command_sandbox::contained_reads_scoped()
                && mode.reviews_effects()
                && decision != AccessDecision::Allow
        }
        CapabilityKind::CommandMutation { sandbox } => {
            !(decision == AccessDecision::Allow
                && *mode == AccessMode::Auto
                && matches!(
                    sandbox,
                    CommandSandbox::ProjectWrite | CommandSandbox::ProjectAndFolders
                ))
        }
        CapabilityKind::Network => true,
        _ => false,
    };
    let opted_out = args["sandbox"].as_str() == Some("none");
    uncontained
        && (opted_out
            || !butler_platform::command_sandbox::secret_reads_deniable()
                && command_scope_unresolved(args["command"].as_str().unwrap_or("")))
}
async fn target_scope(
    owner: &GuidedTools,
    call: &ModelRoundToolCall,
    args: &Value,
    kind: CapabilityKind,
    allowed_folders: Vec<PathBuf>,
) -> Result<(TargetScope, Vec<PathBuf>, Vec<PathBuf>), BtccError> {
    if call.name == ToolName::SwitchFolder {
        return Ok((folder_scope(owner, args).await, Vec::new(), Vec::new()));
    }
    let consented = owner.folder_consented();
    let root = owner.current_workspace()?;
    let project = consented.then(|| root.clone());
    let data = owner.binding.butler_data.clone();
    let protected = owner.binding.protected_ledger_roots.clone();
    let attachments = owner.binding.attachment_files.clone();
    let installation = owner.binding.installation_root.clone();
    let args = args.clone();
    let name = call.name.clone();
    let ask_always = owner.access_mode() == AccessMode::AskAlways;
    // The container confines reads to admitted roots even when some targets are unresolved.
    let container = !ask_always
        && kind == CapabilityKind::CommandObservation { sandboxed: true }
        && butler_platform::command_sandbox::contained_reads_scoped();
    tokio::task::spawn_blocking(move || {
        let folder_roots = FolderRoots {
            butler_data: &data,
            protected_roots: &protected,
            installation_root: installation.as_deref(),
        };
        let allowed_folders: Vec<_> = allowed_folders
            .into_iter()
            .filter(|path| {
                allowed_folder(&path.to_string_lossy(), &folder_roots).as_ref() == Ok(path)
            })
            .collect();
        let roots = ScopeRoots {
            allowed_folders: &allowed_folders,
            attachments: &attachments,
            project: project.as_deref(),
            butler_data: &data,
            protected_ledger_roots: &protected,
            installation_root: installation.as_deref(),
        };
        let mut scope = classify_call(&roots, &root, &name, &args, kind, container);
        let read_folders = if scope != TargetScope::ProjectFolder
            && matches!(
                kind,
                CapabilityKind::FileRead | CapabilityKind::CommandObservation { .. }
            ) {
            call_read_grant_folders(&roots, &folder_roots, &root, &name, &args, container)
        } else {
            Vec::new()
        };
        // Ask always: an allowed folder covers a call only when every target lies in one.
        if ask_always
            && scope == TargetScope::AllowedFolder
            && classify_call(
                &ScopeRoots {
                    project: None,
                    ..roots
                },
                &root,
                &name,
                &args,
                kind,
                container,
            ) != TargetScope::AllowedFolder
        {
            scope = TargetScope::ProjectFolder;
        }
        (scope, allowed_folders, read_folders)
    })
    .await
    .map_err(|e| BtccError::relayed("scope_classification_failed", e.to_string()))
}

fn classify_call(
    roots: &ScopeRoots<'_>,
    root: &Path,
    name: &str,
    args: &Value,
    kind: CapabilityKind,
    container: bool,
) -> TargetScope {
    if name == "run_command" {
        let command = args["command"].as_str().unwrap_or("");
        if !container && command_scope_unresolved(command) {
            return TargetScope::Outside;
        }
        let Ok(cwd) = butler_platform::tool_paths::parse(root, args["cwd"].as_str().unwrap_or("."))
        else {
            return TargetScope::Outside;
        };
        let cwd = root.join(cwd);
        let targets = command_targets(command, &cwd, container);
        command_target_scope(
            roots,
            &cwd,
            &targets.iter().map(String::as_str).collect::<Vec<_>>(),
            kind,
        )
    } else {
        file_targets(name, args).map_or(TargetScope::Outside, |targets| {
            classify_targets(roots, root, &targets)
        })
    }
}

fn call_read_grant_folders(
    roots: &ScopeRoots<'_>,
    folders: &FolderRoots<'_>,
    root: &Path,
    name: &str,
    args: &Value,
    container: bool,
) -> Vec<PathBuf> {
    if name == "run_command" {
        let command = args["command"].as_str().unwrap_or("");
        if !container && command_scope_unresolved(command) {
            return Vec::new();
        }
        let Ok(cwd) = butler_platform::tool_paths::parse(root, args["cwd"].as_str().unwrap_or("."))
        else {
            return Vec::new();
        };
        let cwd = root.join(cwd);
        let targets = command_targets(command, &cwd, container);
        read_grant_folders(
            roots,
            folders,
            &cwd,
            &targets.iter().map(String::as_str).collect::<Vec<_>>(),
        )
    } else {
        file_targets(name, args).map_or_else(Vec::new, |targets| {
            read_grant_folders(roots, folders, root, &targets)
        })
    }
}

fn command_targets(command: &str, cwd: &Path, container: bool) -> Vec<String> {
    use butler_platform::command_sandbox::{normalize_path_token, path_script, path_tokens};

    let words = butler_turn::btcc::command_segments(path_script(command))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|word| !word.text.starts_with('-'))
        .map(|word| normalize_path_token(&word.text));
    let mut targets = vec![cwd.to_string_lossy().into_owned()];
    targets.extend(
        path_tokens(command)
            .into_iter()
            .filter(|token| !token.starts_with('-'))
            .map(normalize_path_token)
            .chain(words)
            .filter(|word| {
                !container
                    || (!command_scope_unresolved(word)
                        && butler_platform::tool_paths::resolve(cwd, word)
                            .is_ok_and(|path| !butler_platform::secure_fs::ambiguous_path(&path)))
            }),
    );
    targets
}

fn file_targets<'a>(name: &str, args: &'a Value) -> Option<Vec<&'a str>> {
    let paths = |list: &str| -> Vec<&str> {
        args[list]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|item| item["path"].as_str())
            .collect()
    };
    match name {
        "read_file" => Some(paths("requests")),
        "write_file" | "edit_file" => {
            let mut targets = paths("edits");
            targets.extend(args["path"].as_str());
            (!targets.is_empty()).then_some(targets)
        }
        _ => Some(vec![args["root"].as_str().unwrap_or(".")]),
    }
}

/// A folder switch stays in scope within a consented folder or its
/// repository; a refused folder is outside (its preparation reports why).
async fn folder_scope(owner: &GuidedTools, args: &Value) -> TargetScope {
    let contained = super::effect::session_folder::relation(owner, args)
        .await
        .is_some_and(FolderRelation::contained);
    if contained && owner.folder_consented() {
        TargetScope::ProjectFolder
    } else {
        TargetScope::Outside
    }
}
pub(super) fn resumes(owner: &GuidedTools, occurrence: &str) -> bool {
    owner.binding.authority_request_ref.is_some()
        && owner.binding.authority_source_call_id.as_deref() == Some(occurrence)
        && !*owner.authority_consumed.lock()
}

/// Boundaries whose decision never depends on the filesystem.
pub(super) fn for_kind(owner: &GuidedTools, kind: CapabilityKind) -> AccessDecision {
    decide(
        &owner.access_mode(),
        AccessRequest {
            kind,
            risk: ApprovalRisk::Medium,
            scope: TargetScope::NoTarget,
            taint: owner.taint(),
        },
    )
}

/// Explain effective project-write availability without disabling run_command:
/// explicit approval and the other permission tiers remain usable.
pub(super) async fn sandbox_report(owner: &GuidedTools) -> Result<Value, BtccError> {
    let setting = sandbox_enabled(owner).await;
    let enabled = setting == Some(true);
    let caps = tokio::task::spawn_blocking(butler_platform::command_sandbox::capabilities)
        .await
        .map_err(|error| BtccError::relayed("sandbox_probe_failed", error.to_string()))?;
    let reason = if setting.is_none() {
        Some("settings_unavailable")
    } else if !enabled {
        Some("disabled_by_user")
    } else if !caps.project_write_available() {
        match caps.project_write {
            butler_platform::command_sandbox::Level::Unavailable(reason) => Some(reason),
            _ => Some("sandbox_unavailable"),
        }
    } else {
        None
    };
    Ok(
        serde_json::json!({"enabled":enabled, "available":caps.project_write_available(),
        "project_write":enabled && caps.project_write_available(), "disabled_reason":reason,
        "when_unavailable":"Auto project-write commands require approval."}),
    )
}
