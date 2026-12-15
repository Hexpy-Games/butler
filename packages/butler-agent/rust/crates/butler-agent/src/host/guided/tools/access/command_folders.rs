//! Where a command reaches outside the project, from its structured
//! arguments only (`cwd` and `folders`); the command text is never read.
//! [`reach`] and [`need`] resolve links: call them from a blocking worker.
use butler_platform::command_sandbox;
use butler_platform::secure_fs::{canonicalize, is_within};
use butler_turn::btcc::{BtccError, CapabilityKind, PermissionRules, TargetScope};
use butler_turn::workspace::{
    FolderRefusal, FolderRoots, allowed_folder, change_folder, looks_sensitive,
};
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// The folders a command reaches outside the project. `cwd` is set when its
/// working folder lies outside and cannot be granted.
#[derive(Default)]
pub(super) struct Reach {
    pub cwd: Option<PathBuf>,
    /// The working folder when it lies outside the project and can be granted.
    pub outside: Option<PathBuf>,
    pub read: Vec<PathBuf>,
    pub write: Vec<PathBuf>,
}

impl Reach {
    /// The working folder and every reached folder, for saved-ask checks.
    pub(super) fn paths(&self) -> impl Iterator<Item = &PathBuf> {
        self.cwd.iter().chain(&self.read).chain(&self.write)
    }
}

/// Folders by the access a command gets in them.
#[derive(Clone, Debug, Default)]
pub(super) struct Roots {
    pub write: Vec<PathBuf>,
    pub read: Vec<PathBuf>,
}

pub(super) enum Need {
    /// Nothing is uncovered: the grants that cover the reached folders.
    Covered(Roots),
    /// The grants that cover part of the call, and the uncovered folders the card offers.
    Ask(Roots, Roots),
    Refused(PathBuf),
}

/// Saved grants, each already validated: writes with `change_folder`, reads with `allowed_folder`.
pub(super) struct Grants {
    pub write: Vec<PathBuf>,
    pub read: Vec<PathBuf>,
}

/// The folders a command reaches outside the project, or `Err` with a
/// declared folder no command may be given.
pub(super) fn reach(
    args: &Value,
    cwd: &Path,
    project: Option<&Path>,
    folders: &FolderRoots<'_>,
    (mutation, env): (bool, &HashMap<String, String>),
) -> Result<Reach, PathBuf> {
    let data = canonical(folders.butler_data);
    let project = project
        .map(canonical)
        .filter(|root| !is_within(&data, root) && command_sandbox::contained_root(root, env));
    let inside = |path: &Path| project.as_deref().is_some_and(|root| is_within(path, root));
    let mut reach = Reach::default();
    let cwd = canonical(cwd);
    if !inside(&cwd) {
        let grantable = if mutation {
            change_folder(&cwd.to_string_lossy(), folders)
        } else {
            allowed_folder(&cwd.to_string_lossy(), folders)
        };
        match grantable {
            Ok(path) if !command_sandbox::contained_grantable(&path, env) => {
                reach.cwd = Some(cwd.clone());
            }
            Ok(path) if mutation => reach.write.push(path.clone()),
            Ok(path) => reach.read.push(path.clone()),
            Err(_) => reach.cwd = Some(cwd.clone()),
        }
        if reach.cwd.is_none() {
            reach.outside = Some(cwd.clone());
        }
    }
    for item in args["folders"].as_array().into_iter().flatten() {
        let Some(requested) = item["path"].as_str() else {
            continue;
        };
        let write = item["access"] == "write";
        let Some(path) = declared(requested, &cwd, write, folders)? else {
            continue;
        };
        let sandboxed = if write {
            command_sandbox::folder_write_available()
        } else {
            command_sandbox::approval_free_reads()
        };
        if !sandboxed {
            continue;
        }
        if inside(&path) {
            continue;
        }
        if !command_sandbox::contained_grantable(&path, env) {
            return Err(path);
        }
        let list = if write {
            &mut reach.write
        } else {
            &mut reach.read
        };
        if !list.contains(&path) {
            list.push(path);
        }
    }
    Ok(reach)
}

/// One declared folder: `~` expanded, taken from `cwd`, canonical, a file
/// replaced by its parent. A missing write folder is refused unless its
/// parent exists; it is checked through that parent and never created (the
/// command creates it).
fn declared(
    requested: &str,
    cwd: &Path,
    write: bool,
    folders: &FolderRoots<'_>,
) -> Result<Option<PathBuf>, PathBuf> {
    let Ok(path) = butler_platform::tool_paths::resolve(cwd, requested) else {
        return Ok(None);
    };
    let (path, parent) = match canonicalize(&path) {
        Ok(real) if real.is_file() => (
            real.parent()
                .map_or_else(|| real.clone(), Path::to_path_buf),
            None,
        ),
        Ok(real) => (real, None),
        Err(_) if write => {
            let real_parent = path.parent().and_then(|parent| canonicalize(parent).ok());
            let (Some(parent), Some(name)) = (real_parent, path.file_name()) else {
                return Err(path);
            };
            if looks_sensitive(&path.to_string_lossy()) {
                return Err(path);
            }
            (parent.join(name), Some(parent))
        }
        Err(_) => return Ok(None),
    };
    // A new folder cannot contain Butler's data: its parent only has to be
    // allowed (nothing protected lies above it).
    let granted = match &parent {
        Some(parent) => allowed_folder(&parent.to_string_lossy(), folders),
        None if write => change_folder(&path.to_string_lossy(), folders),
        None => allowed_folder(&path.to_string_lossy(), folders),
    };
    match granted {
        Err(FolderRefusal::Protected) => Err(path),
        _ => Ok(Some(path)),
    }
}

/// Which reached folders the saved grants cover, and which need the user.
pub(super) fn need(reach: &Reach, grants: &Grants) -> Need {
    let mut covered = Roots::default();
    let mut uncovered = Roots::default();
    sort(
        &reach.write,
        &grants.write,
        &mut covered.write,
        &mut uncovered.write,
    );
    // Where contained reads reach the whole computer (macOS, Linux), a read
    // folder needs nothing; read roots open no sockets.
    if command_sandbox::contained_reads_scoped() {
        sort(
            &reach.read,
            &grants.read,
            &mut covered.read,
            &mut uncovered.read,
        );
    }
    if uncovered.write.is_empty() && uncovered.read.is_empty() {
        Need::Covered(covered)
    } else {
        Need::Ask(covered, uncovered)
    }
}

fn sort(
    paths: &[PathBuf],
    grants: &[PathBuf],
    covered: &mut Vec<PathBuf>,
    uncovered: &mut Vec<PathBuf>,
) {
    for path in paths {
        match grants.iter().find(|grant| is_within(path, grant)) {
            Some(grant) if !covered.contains(grant) => covered.push(grant.clone()),
            Some(_) => {}
            None => uncovered.push(path.clone()),
        }
    }
}

fn canonical(path: &Path) -> PathBuf {
    canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

/// A command's scope from its structured reach (never its text) and the
/// saved grants that cover it.
pub(super) async fn command_scope(
    owner: &super::GuidedTools,
    args: &Value,
    kind: CapabilityKind,
    rules: PermissionRules,
) -> Result<super::Scoped, BtccError> {
    let root = owner.current_workspace()?;
    let project = owner.folder_consented().then(|| root.clone());
    let data = owner.binding.butler_data.clone();
    let protected = owner.binding.protected_ledger_roots.clone();
    let installation = owner.binding.installation_root.clone();
    let args = args.clone();
    let mutation = matches!(kind, CapabilityKind::CommandMutation { .. });
    let env = owner.command.host_environment();
    tokio::task::spawn_blocking(move || {
        let folders = FolderRoots {
            butler_data: &data,
            protected_roots: &protected,
            installation_root: installation.as_deref(),
        };
        let cwd = butler_platform::tool_paths::resolve(&root, args["cwd"].as_str().unwrap_or("."))
            .unwrap_or_else(|_| root.clone());
        let saved = rules.command_folders.clone();
        let mut grants = grants(rules, &folders);
        // A saved command grant the sandbox cannot hold lets commands run there
        // uncontained; it never opens a contained read or write.
        let uncontained: Vec<PathBuf> = saved
            .into_iter()
            .filter(|g| !grants.write.contains(g) || !command_sandbox::contained_grantable(g, &env))
            .collect();
        grants.write.retain(|g| !uncontained.contains(g));
        grants.read.retain(|g| !uncontained.contains(g));
        let (reach, need) = match reach(&args, &cwd, project.as_deref(), &folders, (mutation, &env))
        {
            Ok(reach) => {
                let need = need(&reach, &grants);
                (reach, need)
            }
            Err(path) => (Reach::default(), Need::Refused(path)),
        };
        // The grant of the call's own kind that holds its outside working folder.
        let kind_grants = if mutation {
            &grants.write
        } else {
            &grants.read
        };
        let cwd_grant = reach.outside.as_ref().and_then(|cwd| {
            kind_grants
                .iter()
                .find(|grant| is_within(cwd, grant))
                .cloned()
        });
        command_scoped(&cwd, &reach, need, (cwd_grant, mutation), &uncontained)
    })
    .await
    .map_err(|e| BtccError::relayed("scope_classification_failed", e.to_string()))
}

/// The saved grants that can cover a command: writes by settings and
/// command folders, reads also by read folders.
fn grants(rules: PermissionRules, folders: &FolderRoots<'_>) -> Grants {
    type Check = fn(&str, &FolderRoots<'_>) -> Result<PathBuf, FolderRefusal>;
    let valid = |paths: Vec<PathBuf>, check: Check| -> Vec<PathBuf> {
        paths
            .into_iter()
            .filter(|path| check(&path.to_string_lossy(), folders).as_ref() == Ok(path))
            .collect()
    };
    let write = rules.folders.iter().chain(&rules.command_folders).cloned();
    Grants {
        write: valid(write.collect(), change_folder),
        read: valid(
            rules
                .folders
                .into_iter()
                .chain(rules.read_folders)
                .chain(rules.command_folders)
                .collect(),
            allowed_folder,
        ),
    }
}

/// A call is in an allowed folder, so a grant answers its card, only when
/// its working folder itself lies outside the project inside a grant.
/// Declared outside folders never make a call in the project card-free;
/// their grants still become its write roots.
/// An ungranted working folder is offered as a command grant that lets later
/// commands there run uncontained.
fn command_scoped(
    cwd: &Path,
    reach: &Reach,
    need: Need,
    (cwd_grant, mutation): (Option<PathBuf>, bool),
    uncontained: &[PathBuf],
) -> super::Scoped {
    let mut scoped = super::Scoped::of(TargetScope::ProjectFolder);
    scoped.reached = Some((cwd.to_path_buf(), reach.paths().cloned().collect()));
    if reach.cwd.is_some() {
        scoped.scope = TargetScope::Outside;
        scoped.ungranted_cwd = true;
        scoped.offer = vec![cwd.to_path_buf()];
        if let Some(grant) = uncontained.iter().find(|g| is_within(cwd, g)) {
            scoped.covering = vec![grant.clone()];
        }
        return scoped;
    }
    // A read in its outside working folder reaches the grant that holds it.
    if let Some(root) = cwd_grant.clone().filter(|_| !mutation) {
        scoped.allowed_folders.push(root);
    }
    let covered = match need {
        Need::Refused(path) => {
            scoped.refused = Some(path);
            return scoped;
        }
        Need::Covered(covered) => {
            if cwd_grant.is_some() {
                scoped.scope = TargetScope::AllowedFolder;
            } else {
                scoped.covered = false;
            }
            covered
        }
        Need::Ask(covered, offer) => {
            scoped.scope = TargetScope::Outside;
            scoped.covered = false;
            scoped.offer = offer.write;
            scoped.read_offer = offer.read;
            covered
        }
    };
    scoped.allowed_folders.extend(covered.read);
    scoped.covering = covered.write;
    scoped
}
