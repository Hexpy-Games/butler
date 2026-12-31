//! Admission decisions and blocking target classification for guided tools.
mod command_folders;
mod folder_asks;
mod folder_grants;
use super::GuidedTools;
use butler_core::tool_protocol::ToolName;
use butler_turn::btcc::{
    AccessDecision, AccessMode, AccessRequest, BtccError, CapabilityKind, CommandSandbox,
    FolderOffer, GrantUse, ModelRoundToolCall, RuleVerdict, TargetScope, ToolExecutionError,
    TurnTaint, apply_allow, decide, needs_scope, rule_verdict,
};
use butler_turn::workspace::{
    FolderRelation, FolderRoots, ScopeRoots, allowed_folder, classify_targets,
};
pub(super) use folder_asks::{FolderAsk, command_grants_apply};
use serde_json::Value;
use std::path::{Path, PathBuf};

/// The tool error of a declared folder no command may be given.
pub(super) const FOLDER_NOT_GRANTABLE: &str = "This folder holds secrets or Butler data, or the sandbox cannot open it; commands cannot be given it.";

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
    // With command isolation off, Auto asks for every command it would have
    // contained; the other asking modes already ask for mutations, which
    // then run uncontained as the setting says.
    let mode = owner.access_mode();
    let isolated = match kind {
        CapabilityKind::CommandMutation { .. } => mode.reviews_effects(),
        CapabilityKind::CommandObservation { sandboxed: false } => mode == AccessMode::Auto,
        _ => false,
    };
    if isolated && sandbox_enabled(owner).await != Some(true) {
        kind = CapabilityKind::CommandMutation {
            sandbox: CommandSandbox::Disabled,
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
    /// The kind the call runs as: a command whose working folder cannot be
    /// granted runs like `sandbox: "none"`.
    pub kind: CapabilityKind,
    /// A declared folder no command may be given; the call is refused.
    pub refused: Option<PathBuf>,
    /// What a saved "always ask" folder rule did to the call.
    pub folder_ask: FolderAsk,
    pub allowed_folders: Vec<PathBuf>,
    grant: Option<folder_grants::GrantKind>,
    pub offer: Vec<PathBuf>,
    /// Folders a command card offers to read in.
    pub read_offer: Vec<PathBuf>,
    /// The call's own-kind grants that cover it; a command may write in them.
    pub granted_roots: Vec<PathBuf>,
}

impl ClassifiedAccess {
    pub(super) fn folder_offer(&self) -> Option<FolderOffer> {
        let grant = self.grant?;
        if self.offer.is_empty() && self.read_offer.is_empty() {
            return None;
        }
        let strings = |paths: &[PathBuf]| {
            paths
                .iter()
                .map(|path| path.to_string_lossy().into_owned())
                .collect()
        };
        Some(FolderOffer {
            kind: if self.read_offer.is_empty() {
                grant.rule_kind()
            } else {
                "command_folder"
            }
            .into(),
            folders: strings(&self.offer),
            read_folders: strings(&self.read_offer),
        })
    }
}

/// One call's classification before the mode decides.
struct Scoped {
    scope: TargetScope,
    allowed_folders: Vec<PathBuf>,
    offer: Vec<PathBuf>,
    read_offer: Vec<PathBuf>,
    /// Grants of the call's own kind that cover it.
    covering: Vec<PathBuf>,
    /// Whether `covering` answers the whole call, so it may settle the card.
    covered: bool,
    /// A command's working folder and the folders it reaches, for saved asks.
    reached: Option<(PathBuf, Vec<PathBuf>)>,
    refused: Option<PathBuf>,
    /// A command's working folder lies outside and cannot be granted.
    ungranted_cwd: bool,
}

impl Scoped {
    fn of(scope: TargetScope) -> Self {
        Self {
            scope,
            allowed_folders: Vec::new(),
            offer: Vec::new(),
            read_offer: Vec::new(),
            covering: Vec::new(),
            covered: true,
            reached: None,
            refused: None,
            ungranted_cwd: false,
        }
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
    mut kind: CapabilityKind,
) -> Result<ClassifiedAccess, BtccError> {
    let mode = &owner.access_mode();
    let command =
        (call.name == ToolName::RunCommand).then(|| args["command"].as_str().unwrap_or(""));
    let mut grant = folder_grants::GrantKind::of(owner, kind).await;
    let classify = needs_scope(mode, kind) || grant.is_some() && mode.reviews_effects();
    let ask_kind = folder_asks::ask_kind(kind);
    let mut rules = if command.is_some() || classify || ask_kind.is_some() {
        owner.permission_rules().await?
    } else {
        Default::default()
    };
    let entries = folder_asks::entries(&mut rules, ask_kind);
    let verdict = command.map_or(RuleVerdict::NoRule, |line| {
        rule_verdict(line, &rules.commands)
    });
    if verdict == RuleVerdict::Deny {
        return Ok(ClassifiedAccess::denied_by_rule(kind));
    }
    let scoped = if !(classify || command.is_some() && verdict == RuleVerdict::Allow) {
        Scoped::of(TargetScope::NoTarget)
    } else if command.is_some() {
        command_folders::command_scope(owner, args, kind, rules).await?
    } else {
        let granted = grant.map_or_else(Vec::new, |grant| grant.granted(&mut rules));
        let mut folders = rules.folders;
        if grant == Some(folder_grants::GrantKind::Read) {
            folders.extend(rules.read_folders);
        }
        target_scope(owner, call, args, folders, (grant, granted)).await?
    };
    if let Some(path) = scoped.refused {
        return Ok(ClassifiedAccess::refused(kind, path));
    }
    if scoped.ungranted_cwd {
        kind = CapabilityKind::CommandMutation {
            sandbox: CommandSandbox::Declined,
        };
        grant = Some(folder_grants::GrantKind::Command);
    }
    let writable = folder_asks::writable(owner, kind, &scoped.allowed_folders, &scoped.covering)?;
    let reached = scoped.reached.clone();
    let asked = folder_asks::asked(owner, call, args, (entries, writable, reached)).await?;
    let decision = decide(
        mode,
        AccessRequest {
            kind,
            scope: scoped.scope,
            taint: owner.taint(),
        },
    );
    let decision = signin_taint(owner, call, args, decision);
    let decision = remote_taint(owner, call, kind, decision);
    let decision = uncontained_taint(owner, kind, decision);
    let decision = super::turn_guard::unrequested_delete(owner, kind, decision);
    let mut access = settled(kind, grant, decision, scoped, command.is_some());
    access.decision = apply_allow(access.decision, verdict, access.scope);
    folder_asks::overlay(&mut access, asked);
    Ok(access)
}

/// The classified call once its grants settle the decision. A command keeps
/// the grants that cover it as write roots whatever settles its card.
fn settled(
    kind: CapabilityKind,
    grant: Option<folder_grants::GrantKind>,
    decision: AccessDecision,
    scoped: Scoped,
    command: bool,
) -> ClassifiedAccess {
    let Scoped {
        mut scope,
        mut allowed_folders,
        offer,
        read_offer,
        covering,
        covered,
        ..
    } = scoped;
    let read_offer = if decision == AccessDecision::Ask(GrantUse::Honor) {
        read_offer
    } else {
        Vec::new()
    };
    let answer = if covered {
        covering.clone()
    } else {
        Vec::new()
    };
    let (decision, offer, settled) = folder_grants::settle(grant, decision, offer, answer);
    let granted_roots = if command { covering } else { settled };
    if !granted_roots.is_empty() {
        if !command {
            scope = TargetScope::AllowedFolder;
        }
        allowed_folders.extend(granted_roots.iter().cloned());
    }
    ClassifiedAccess {
        decision,
        scope,
        kind,
        refused: None,
        folder_ask: FolderAsk::None,
        allowed_folders,
        grant,
        offer,
        read_offer,
        granted_roots,
    }
}

fn signin_taint(
    owner: &GuidedTools,
    call: &ModelRoundToolCall,
    args: &Value,
    mut decision: AccessDecision,
) -> AccessDecision {
    if matches!(
        call.name.as_str(),
        "create_automation" | "update_automation"
    ) && owner.taint() == TurnTaint::External
        && ["browser_signin", "browser_payment"]
            .iter()
            .any(|key| args[*key] == true)
        && !matches!(decision, AccessDecision::Deny(_))
    {
        decision = AccessDecision::Ask(GrantUse::Ignore);
    }
    decision
}

/// Standing permissions do not cover a remote command after outside content. A contained
/// command may use a grant given in this turn after the outside content. An uncontained
/// command may not, because a file it runs can change after the card.
fn remote_taint(
    owner: &GuidedTools,
    call: &ModelRoundToolCall,
    kind: CapabilityKind,
    decision: AccessDecision,
) -> AccessDecision {
    if call.name == "run_command"
        && call.arguments.get("state_effect").and_then(Value::as_str) == Some("remote_observation")
        && owner.taint() == TurnTaint::External
        && owner.access_mode() != AccessMode::FullAccess
        && !matches!(decision, AccessDecision::Deny(_))
    {
        AccessDecision::Ask(match kind {
            CapabilityKind::CommandMutation {
                sandbox: CommandSandbox::Host,
            } => GrantUse::ThisTurn,
            _ => GrantUse::Ignore,
        })
    } else {
        decision
    }
}

/// After external content, a command that runs uncontained (`sandbox:
/// "none"`, or an ungrantable working folder) always asks, and no standing
/// permission or prefix rule covers it. Reads the request kind only.
fn uncontained_taint(
    owner: &GuidedTools,
    kind: CapabilityKind,
    decision: AccessDecision,
) -> AccessDecision {
    if kind
        == (CapabilityKind::CommandMutation {
            sandbox: CommandSandbox::Declined,
        })
        && owner.taint() != TurnTaint::Clean
        && owner.access_mode() != AccessMode::FullAccess
        && !matches!(decision, AccessDecision::Deny(_))
    {
        AccessDecision::Ask(GrantUse::Ignore)
    } else {
        decision
    }
}

async fn target_scope(
    owner: &GuidedTools,
    call: &ModelRoundToolCall,
    args: &Value,
    allowed_folders: Vec<PathBuf>,
    (grant, granted): (Option<folder_grants::GrantKind>, Vec<PathBuf>),
) -> Result<Scoped, BtccError> {
    if call.name == ToolName::SwitchFolder {
        return Ok(Scoped::of(folder_scope(owner, args).await));
    }
    let consented = owner.folder_consented();
    let root = owner.current_workspace()?;
    let project = consented.then(|| root.clone());
    let data = owner.binding.butler_data.clone();
    let protected = owner.binding.protected_ledger_roots.clone();
    let attachment_ids = owner.binding.attachment_ids.clone();
    let owner_session = owner.binding.owner_session_id.clone();
    let installation = owner.binding.installation_root.clone();
    let args = args.clone();
    let name = call.name.clone();
    let ask_always = owner.access_mode() == AccessMode::AskAlways;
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
        let attachments = if file_targets(&name, &args).is_some() {
            let ids =
                super::super::attachment_files::readable(&data, &owner_session, &attachment_ids);
            super::super::attachment_files::paths(&data, &ids)
        } else {
            Vec::new()
        };
        let roots = ScopeRoots {
            allowed_folders: &allowed_folders,
            attachments: &attachments,
            project: project.as_deref(),
            butler_data: &data,
            protected_ledger_roots: &protected,
            installation_root: installation.as_deref(),
        };
        let mut scope = file_scope(&roots, &root, &name, &args);
        let call = folder_grants::CallFacts {
            root: &root,
            name: &name,
            args: &args,
        };
        let (offer, covering) =
            folder_grants::scope(grant, &roots, &folder_roots, &call, granted, scope);
        // Ask always: an allowed folder covers a call only when every target lies in one.
        let without_project = ScopeRoots {
            project: None,
            ..roots
        };
        if ask_always
            && scope == TargetScope::AllowedFolder
            && file_scope(&without_project, &root, &name, &args) != TargetScope::AllowedFolder
        {
            scope = TargetScope::ProjectFolder;
        }
        Scoped {
            allowed_folders,
            offer,
            covering,
            ..Scoped::of(scope)
        }
    })
    .await
    .map_err(|e| BtccError::relayed("scope_classification_failed", e.to_string()))
}

fn file_scope(roots: &ScopeRoots<'_>, root: &Path, name: &str, args: &Value) -> TargetScope {
    file_targets(name, args).map_or(TargetScope::Outside, |targets| {
        classify_targets(roots, root, &targets)
    })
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
