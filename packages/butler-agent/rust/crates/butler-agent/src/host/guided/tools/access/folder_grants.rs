//! Folder grants: each kind covers only its own kind of call.
use super::GuidedTools;
use butler_turn::btcc::{
    AccessDecision, CapabilityKind, CommandSandbox, GrantUse, ModelRoundToolCall, PermissionRules,
    TargetScope, ToolCallOrigin, command_scope_unresolved,
};
use butler_turn::workspace::{
    FolderRoots, ScopeRoots, change_folder, change_grant_folders, classify_targets,
    read_grant_folders,
};
use serde_json::Value;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum GrantKind {
    Read,
    Write,
    Command,
}

impl GrantKind {
    /// The rule kind an offer of this grant saves.
    pub(super) fn rule_kind(self) -> &'static str {
        match self {
            Self::Read => "read_folder",
            Self::Write => "write_folder",
            Self::Command => "command_folder",
        }
    }

    /// Command grants exist only where the folder sandbox can contain them.
    /// An external runner writes and runs outside Butler's containment, so its
    /// write or command has no grant kind (never covered, never offered).
    pub(super) async fn of(
        owner: &GuidedTools,
        call: &ModelRoundToolCall,
        kind: CapabilityKind,
    ) -> Option<Self> {
        let external = call.origin == Some(ToolCallOrigin::External);
        match kind {
            CapabilityKind::FileRead | CapabilityKind::CommandObservation { .. } => {
                Some(Self::Read)
            }
            _ if external => None,
            CapabilityKind::FileEdit => Some(Self::Write),
            CapabilityKind::CommandMutation {
                sandbox: CommandSandbox::ProjectAndFolders,
            } if super::sandbox_enabled(owner).await == Some(true) => Some(Self::Command),
            _ => None,
        }
    }

    /// The stored grants of this kind (moved out of `rules`).
    pub(super) fn granted(self, rules: &mut PermissionRules) -> Vec<PathBuf> {
        match self {
            Self::Write => std::mem::take(&mut rules.write_folders),
            Self::Command => std::mem::take(&mut rules.command_folders),
            Self::Read => Vec::new(),
        }
    }
}

pub(super) struct CallFacts<'a> {
    pub root: &'a Path,
    pub name: &'a str,
    pub args: &'a Value,
    pub kind: CapabilityKind,
    pub container: bool,
}

/// The cwd-or-root base and targets of a call, as admission classifies them.
pub(super) fn call_targets(call: &CallFacts<'_>) -> Option<(PathBuf, Vec<String>)> {
    if call.name == "run_command" {
        let command = call.args["command"].as_str().unwrap_or("");
        if !call.container && command_scope_unresolved(command) {
            return None;
        }
        let cwd = call.root.join(
            butler_platform::tool_paths::parse(call.root, call.args["cwd"].as_str().unwrap_or("."))
                .ok()?,
        );
        let targets = super::command_targets(command, &cwd, call.container);
        Some((cwd, targets))
    } else {
        super::file_targets(call.name, call.args).map(|targets| {
            (
                call.root.to_path_buf(),
                targets.into_iter().map(str::to_owned).collect(),
            )
        })
    }
}

type GrantFn = fn(&ScopeRoots<'_>, &FolderRoots<'_>, &Path, &[&str]) -> Vec<PathBuf>;

fn grant_folders(
    roots: &ScopeRoots<'_>,
    folders: &FolderRoots<'_>,
    call: &CallFacts<'_>,
    grant: GrantFn,
) -> Vec<PathBuf> {
    let Some((base, targets)) = call_targets(call) else {
        return Vec::new();
    };
    grant(
        roots,
        folders,
        &base,
        &targets.iter().map(String::as_str).collect::<Vec<_>>(),
    )
}

fn within<'a>(roots: &ScopeRoots<'a>, folders: &'a [PathBuf]) -> ScopeRoots<'a> {
    ScopeRoots {
        project: None,
        allowed_folders: folders,
        ..*roots
    }
}

/// Offered only when the offered folders would cover the whole call.
fn change_offer(
    roots: &ScopeRoots<'_>,
    folders: &FolderRoots<'_>,
    call: &CallFacts<'_>,
) -> Vec<PathBuf> {
    // A command grant names the folder it runs in: offer only the cwd's folder;
    // the coverage check below drops the offer when the command names paths outside it.
    let offer = match call_targets(call) {
        Some((base, _)) if call.name == "run_command" => {
            change_grant_folders(roots, folders, &base, &[&*base.to_string_lossy()])
        }
        _ => grant_folders(roots, folders, call, change_grant_folders),
    };
    if !offer.is_empty()
        && super::classify_call(
            &within(roots, &offer),
            call.root,
            call.name,
            call.args,
            call.kind,
            call.container,
        ) == TargetScope::AllowedFolder
    {
        offer
    } else {
        Vec::new()
    }
}

/// The stored grants that cover the call, narrowed to those it reaches.
fn covering(roots: &ScopeRoots<'_>, call: &CallFacts<'_>, granted: &[PathBuf]) -> Vec<PathBuf> {
    if granted.is_empty()
        || super::classify_call(
            &within(roots, granted),
            call.root,
            call.name,
            call.args,
            call.kind,
            call.container,
        ) != TargetScope::AllowedFolder
    {
        return Vec::new();
    }
    let Some((base, targets)) = call_targets(call) else {
        return Vec::new();
    };
    granted
        .iter()
        .filter(|folder| {
            targets.iter().any(|target| {
                classify_targets(
                    &within(roots, std::slice::from_ref(*folder)),
                    &base,
                    &[target.as_str()],
                ) == TargetScope::AllowedFolder
            })
        })
        .cloned()
        .collect()
}

/// (offer, covering) for one call: validates the stored grants of the call's kind with
/// [`change_folder`], then calls [`grant_scope`]. Runs on the blocking worker.
pub(super) fn scope(
    grant: Option<GrantKind>,
    roots: &ScopeRoots<'_>,
    folders: &FolderRoots<'_>,
    call: &CallFacts<'_>,
    granted: Vec<PathBuf>,
    scope: TargetScope,
) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let granted: Vec<_> = granted
        .into_iter()
        .filter(|path| change_folder(&path.to_string_lossy(), folders).as_ref() == Ok(path))
        .collect();
    grant_scope(grant, roots, folders, call, &granted, scope)
}

/// (offer, covering) for one call.
fn grant_scope(
    grant: Option<GrantKind>,
    roots: &ScopeRoots<'_>,
    folders: &FolderRoots<'_>,
    call: &CallFacts<'_>,
    granted: &[PathBuf],
    scope: TargetScope,
) -> (Vec<PathBuf>, Vec<PathBuf>) {
    match grant {
        Some(GrantKind::Read) if scope != TargetScope::ProjectFolder => (
            grant_folders(roots, folders, call, read_grant_folders),
            Vec::new(),
        ),
        Some(GrantKind::Write | GrantKind::Command) => (
            change_offer(roots, folders, call),
            covering(roots, call, granted),
        ),
        _ => (Vec::new(), Vec::new()),
    }
}

/// A folder grant is a standing permission of its own kind. It settles only
/// an Ask that a standing permission may answer, and only such an Ask offers one:
/// `Ask(Ignore)` ignores standing permissions, so it offers no grant of any kind.
/// The one place a call's offer is decided.
pub(super) fn settle(
    grant: Option<GrantKind>,
    decision: AccessDecision,
    offer: Vec<PathBuf>,
    covering: Vec<PathBuf>,
) -> (AccessDecision, Vec<PathBuf>, Vec<PathBuf>) {
    if decision != AccessDecision::Ask(GrantUse::Honor) {
        return (decision, Vec::new(), Vec::new());
    }
    if !matches!(grant, Some(GrantKind::Write | GrantKind::Command)) {
        return (decision, offer, Vec::new());
    }
    (
        if covering.is_empty() {
            decision
        } else {
            AccessDecision::Allow
        },
        offer,
        covering,
    )
}
