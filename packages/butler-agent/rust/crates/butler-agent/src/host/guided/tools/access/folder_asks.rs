//! Saved "always ask" folder rules: which calls they govern, and the fresh card they add.
use super::folder_grants::{CallFacts, call_targets};
use super::{ClassifiedAccess, GuidedTools};
use butler_platform::secure_fs::{canonicalize, is_within};
use butler_turn::btcc::{
    AccessDecision, AccessMode, BtccError, CapabilityKind, DenyReason, FolderEntry, GrantUse,
    ModelRoundToolCall, PermissionRules, TargetScope, winning_ask,
};
use butler_turn::workspace::{ScopeRoots, classify_targets};
use serde_json::Value;
use std::path::{Path, PathBuf};

/// How a saved "always ask" changed the call.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::host::guided::tools) enum FolderAsk {
    #[default]
    None,
    /// It asks fresh; without the rule it would have asked as well.
    Asked,
    /// It asks fresh; without the rule the mode would have run it, so once
    /// approved it runs exactly as it would have then.
    OverAllow,
}

/// A command's working folder and the folders it reaches.
pub(super) type Reached = Option<(PathBuf, Vec<PathBuf>)>;

/// The card reason of a call that a saved "always ask" folder rule governs.
pub(in crate::host::guided::tools) const FOLDER_ASK_REASON: &str = "authority.folderAskReason";

impl ClassifiedAccess {
    /// A command a deny rule refuses: nothing to classify or offer.
    pub(super) fn denied_by_rule(kind: CapabilityKind) -> Self {
        Self::refusal(kind, DenyReason::UserRule, None)
    }

    /// A command that declares a folder no command may be given.
    pub(super) fn refused(kind: CapabilityKind, folder: PathBuf) -> Self {
        Self::refusal(kind, DenyReason::Unsupported, Some(folder))
    }

    fn refusal(kind: CapabilityKind, reason: DenyReason, refused: Option<PathBuf>) -> Self {
        Self {
            decision: AccessDecision::Deny(reason),
            scope: TargetScope::NoTarget,
            kind,
            refused,
            folder_ask: FolderAsk::None,
            allowed_folders: Vec::new(),
            grant: None,
            offer: Vec::new(),
            read_offer: Vec::new(),
            granted_roots: Vec::new(),
        }
    }

    /// The card reason of a call no standing permission may cover, if it is one.
    pub(in crate::host::guided::tools) fn fresh_reason(&self) -> Option<&'static str> {
        (self.folder_ask != FolderAsk::None).then_some(FOLDER_ASK_REASON)
    }
}

/// The folder rule kind whose entries govern a call of this kind. Unlike
/// `GrantKind::of` it ignores the call's origin and sandbox: an ask only adds a card.
pub(super) fn ask_kind(kind: CapabilityKind) -> Option<&'static str> {
    match kind {
        CapabilityKind::FileRead | CapabilityKind::CommandObservation { .. } => Some("read_folder"),
        CapabilityKind::FileEdit => Some("write_folder"),
        CapabilityKind::CommandMutation { .. } => Some("command_folder"),
        _ => None,
    }
}

/// The saved entries of `kind` when one of them asks; empty otherwise, so
/// calls where no ask is saved skip the comparison.
pub(super) fn entries(rules: &mut PermissionRules, kind: Option<&'static str>) -> Vec<FolderEntry> {
    let Some(kind) = kind else {
        return Vec::new();
    };
    let entries: Vec<_> = std::mem::take(&mut rules.folder_entries)
        .into_iter()
        .filter(|entry| entry.kind == kind)
        .collect();
    if entries.iter().any(|entry| entry.ask) {
        entries
    } else {
        Vec::new()
    }
}

/// The folders a changing command may write without a card: the consented
/// project and the settings folders in Auto, and its covering grants.
pub(super) fn writable(
    owner: &GuidedTools,
    kind: CapabilityKind,
    allowed: &[PathBuf],
    covering: &[PathBuf],
) -> Result<Vec<PathBuf>, BtccError> {
    let mut roots = Vec::new();
    if !matches!(kind, CapabilityKind::CommandMutation { .. }) {
        return Ok(roots);
    }
    if owner.access_mode() == AccessMode::Auto {
        if owner.folder_consented() {
            roots.push(owner.current_workspace()?);
        }
        roots.extend_from_slice(allowed);
    }
    roots.extend_from_slice(covering);
    Ok(roots)
}

/// Whether a saved ask governs the call: some target, working folder or writable root is hit.
/// A command's targets are its working folder and the folders it reaches.
pub(super) async fn asked(
    owner: &GuidedTools,
    call: &ModelRoundToolCall,
    args: &Value,
    (entries, writable, reached): (Vec<FolderEntry>, Vec<PathBuf>, Reached),
) -> Result<bool, BtccError> {
    if entries.is_empty() {
        return Ok(false);
    }
    let root = owner.current_workspace()?;
    let (name, args) = (call.name.clone(), args.clone());
    let roots = owned_roots(owner);
    blocking(move || {
        let facts = CallFacts {
            root: &root,
            name: &name,
            args: &args,
        };
        let targets = match reached {
            Some((cwd, reached)) => {
                let mut targets = vec![cwd.clone()];
                targets.extend(reached);
                Some((
                    cwd,
                    targets
                        .iter()
                        .map(|p| p.to_string_lossy().into_owned())
                        .collect(),
                ))
            }
            // No reach was computed (full access): the structured working
            // folder and declared folders still meet a saved ask.
            None if name == "run_command" => Some(declared_targets(&root, &args)),
            None => call_targets(&facts),
        };
        let Some((base, mut targets)) = targets else {
            return true;
        };
        targets.extend(
            writable
                .iter()
                .map(|path| path.to_string_lossy().into_owned()),
        );
        let roots = roots.view();
        targets
            .iter()
            .any(|target| governs(&roots, &base, target, &entries))
    })
    .await
}

/// A command's working folder and its declared `folders`, from its arguments only.
fn declared_targets(root: &Path, args: &Value) -> (PathBuf, Vec<String>) {
    let resolve = |base: &Path, path: &str| butler_platform::tool_paths::resolve(base, path).ok();
    let cwd =
        resolve(root, args["cwd"].as_str().unwrap_or(".")).unwrap_or_else(|| root.to_path_buf());
    let mut targets = vec![cwd.to_string_lossy().into_owned()];
    targets.extend(
        args["folders"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|folder| resolve(&cwd, folder["path"].as_str()?))
            .map(|path| path.to_string_lossy().into_owned()),
    );
    (cwd, targets)
}

/// Whether a saved command ask governs a `preview_start` (its canonical `cwd`).
pub(in crate::host::guided::tools) async fn preview_asked(
    owner: &GuidedTools,
    input: &Value,
) -> Result<bool, BtccError> {
    let Some(cwd) = input["cwd"]
        .as_str()
        .filter(|_| input.get("command").is_some())
    else {
        return Ok(false);
    };
    let entries = entries(&mut owner.permission_rules().await?, Some("command_folder"));
    if entries.is_empty() {
        return Ok(false);
    }
    let (cwd, roots) = (cwd.to_owned(), owned_roots(owner));
    blocking(move || governs(&roots.view(), Path::new(&cwd), &cwd, &entries)).await
}

/// A target is hit when the winning entry over it asks, or when an ask's
/// folder lies inside it (a listing or command reaches below what it names).
fn governs(roots: &ScopeRoots<'_>, base: &Path, target: &str, entries: &[FolderEntry]) -> bool {
    let holds = |folder: &PathBuf| {
        let only = ScopeRoots {
            allowed_folders: std::slice::from_ref(folder),
            ..*roots
        };
        classify_targets(&only, base, &[target]) == TargetScope::AllowedFolder
    };
    let reached = butler_platform::tool_paths::resolve(base, target)
        .ok()
        .map(|path| canonicalize(&path).unwrap_or(path));
    winning_ask(entries, holds)
        || reached.is_some_and(|path| entries.iter().any(|e| e.ask && is_within(&e.folder, &path)))
}

/// Ends a classification with the saved ask: a fresh card that offers nothing,
/// keeping everything else, so an approved call runs as it would have without the rule.
pub(super) fn overlay(access: &mut ClassifiedAccess, asked: bool) {
    if asked && !matches!(access.decision, AccessDecision::Deny(_)) {
        access.folder_ask = if access.decision == AccessDecision::Allow {
            FolderAsk::OverAllow
        } else {
            FolderAsk::Asked
        };
        access.decision = AccessDecision::Ask(GrantUse::Ignore);
        access.offer.clear();
    }
}

/// Whether a folder command grant can apply here: the folder sandbox can
/// contain commands and the user left it on.
pub(in crate::host::guided::tools) async fn command_grants_apply(owner: &GuidedTools) -> bool {
    let available = tokio::task::spawn_blocking(|| {
        butler_platform::command_sandbox::project_write_available()
            && butler_platform::command_sandbox::folder_write_available()
    })
    .await
    .unwrap_or(false);
    available && super::sandbox_enabled(owner).await == Some(true)
}

struct OwnedRoots {
    data: PathBuf,
    protected: Vec<PathBuf>,
    installation: Option<PathBuf>,
}

fn owned_roots(owner: &GuidedTools) -> OwnedRoots {
    OwnedRoots {
        data: owner.binding.butler_data.clone(),
        protected: owner.binding.protected_ledger_roots.clone(),
        installation: owner.binding.installation_root.clone(),
    }
}

impl OwnedRoots {
    fn view(&self) -> ScopeRoots<'_> {
        ScopeRoots {
            attachments: &[],
            project: None,
            allowed_folders: &[],
            butler_data: &self.data,
            protected_ledger_roots: &self.protected,
            installation_root: self.installation.as_deref(),
        }
    }
}

async fn blocking(f: impl FnOnce() -> bool + Send + 'static) -> Result<bool, BtccError> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| BtccError::relayed("scope_classification_failed", e.to_string()))
}
