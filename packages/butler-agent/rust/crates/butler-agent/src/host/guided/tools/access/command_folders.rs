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
    pub read: Vec<PathBuf>,
    pub write: Vec<PathBuf>,
    /// Missing write folders, created after approval before the run.
    pub create: Vec<PathBuf>,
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
        .filter(|root| !is_within(&data, root));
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
            Ok(path) if mutation => reach.write.push(path),
            Ok(path) => reach.read.push(path),
            Err(_) => reach.cwd = Some(cwd.clone()),
        }
    }
    for item in args["folders"].as_array().into_iter().flatten() {
        let Some(requested) = item["path"].as_str() else {
            continue;
        };
        let write = item["access"] == "write";
        let sandboxed = if write {
            command_sandbox::folder_write_available()
        } else {
            command_sandbox::approval_free_reads()
        };
        if !sandboxed {
            continue;
        }
        let Some((path, missing)) = declared(requested, &cwd, write, folders)? else {
            continue;
        };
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
            list.push(path.clone());
        }
        if missing && !reach.create.contains(&path) {
            reach.create.push(path);
        }
    }
    Ok(reach)
}

/// One declared folder: `~` expanded, taken from `cwd`, canonical, a file
/// replaced by its parent. A missing write folder is checked through its
/// nearest existing ancestor and reported missing (`true`).
fn declared(
    requested: &str,
    cwd: &Path,
    write: bool,
    folders: &FolderRoots<'_>,
) -> Result<Option<(PathBuf, bool)>, PathBuf> {
    let Ok(path) = butler_platform::tool_paths::resolve(cwd, requested) else {
        return Ok(None);
    };
    let (path, missing, checked) = match canonicalize(&path) {
        Ok(real) if real.is_file() => (
            real.parent()
                .map_or_else(|| real.clone(), Path::to_path_buf),
            false,
            None,
        ),
        Ok(real) => (real, false, None),
        Err(_) if write => {
            if looks_sensitive(&path.to_string_lossy()) {
                return Err(path);
            }
            let Some((existing, ancestor)) = path
                .ancestors()
                .find_map(|a| canonicalize(a).ok().map(|real| (a, real)))
            else {
                return Ok(None);
            };
            let rest = path.strip_prefix(existing).unwrap_or(Path::new(""));
            (ancestor.join(rest), true, Some(ancestor))
        }
        Err(_) => return Ok(None),
    };
    let check = checked.as_deref().unwrap_or(&path).to_string_lossy();
    let granted = if write {
        change_folder(&check, folders)
    } else {
        allowed_folder(&check, folders)
    };
    match granted {
        Err(FolderRefusal::Protected) => Err(path),
        _ => Ok(Some((path, missing))),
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
    // Where contained reads reach the whole computer and no read root opens
    // sockets (Linux), a read folder needs nothing.
    if command_sandbox::contained_reads_scoped() || command_sandbox::socket_folders_grantable() {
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
        let (reach, need) = match reach(&args, &cwd, project.as_deref(), &folders, (mutation, &env))
        {
            Ok(reach) => {
                let need = need(&reach, &grants(rules, &folders));
                (reach, need)
            }
            Err(path) => (Reach::default(), Need::Refused(path)),
        };
        command_scoped(cwd, reach, need)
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

fn command_scoped(cwd: PathBuf, reach: Reach, need: Need) -> super::Scoped {
    use butler_platform::command_sandbox::{contained_reads_scoped, socket_folders_grantable};
    let mut scoped = super::Scoped::of(TargetScope::ProjectFolder);
    scoped.reached = Some((cwd, reach.paths().cloned().collect()));
    // Where contained reads reach the whole computer and no read root opens
    // sockets (Linux), a read folder is a root without a grant.
    if !contained_reads_scoped() && !socket_folders_grantable() {
        scoped.allowed_folders.extend(reach.read.iter().cloned());
    }
    if reach.cwd.is_some() {
        scoped.scope = TargetScope::Outside;
        scoped.ungranted_cwd = true;
        return scoped;
    }
    scoped.create = reach.create;
    let covered = match need {
        Need::Refused(path) => {
            scoped.refused = Some(path);
            return scoped;
        }
        Need::Covered(covered) => {
            if !covered.write.is_empty() || !covered.read.is_empty() {
                scoped.scope = TargetScope::AllowedFolder;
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
