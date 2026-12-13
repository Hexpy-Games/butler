//! Filesystem scope classification. Call only from a blocking worker.
use super::path_guard::{
    inside_relative, lexical_absolute, looks_sensitive, protected_path, realpath_or_nearest,
};
use super::session_folder::{FolderRoots, allowed_folder, change_folder};
use butler_platform::secure_fs::{ambiguous_path, canonicalize, path_is_within};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum TargetScope {
    NoTarget,
    ProjectFolder,
    AllowedFolder,
    Attachment,
    Outside,
    Protected,
}

pub struct ScopeRoots<'a> {
    pub attachments: &'a [PathBuf],
    pub project: Option<&'a Path>,
    pub allowed_folders: &'a [PathBuf],
    pub butler_data: &'a Path,
    pub protected_ledger_roots: &'a [PathBuf],
    pub installation_root: Option<&'a Path>,
}
pub fn classify_targets(roots: &ScopeRoots<'_>, base: &Path, targets: &[&str]) -> TargetScope {
    if targets.is_empty() {
        return TargetScope::NoTarget;
    }
    let data = realpath_or_nearest(roots.butler_data);
    let project = roots
        .project
        .and_then(|root| canonicalize(root).ok())
        .filter(|project| !path_is_within(&data, project));
    let allowed: Vec<_> = roots
        .allowed_folders
        .iter()
        .filter_map(|folder| canonicalize(folder).ok())
        .collect();
    targets
        .iter()
        .map(|target| classify(roots, base, target, project.as_deref(), &allowed, &data))
        .reduce(|scope, next| match (scope, next) {
            // Attachment execution is uncontained only when every target
            // is an exact attachment, including in mixed project reads.
            (TargetScope::Attachment, TargetScope::ProjectFolder | TargetScope::AllowedFolder)
            | (TargetScope::ProjectFolder | TargetScope::AllowedFolder, TargetScope::Attachment) => TargetScope::Outside,
            _ => scope.max(next),
        })
        .unwrap_or(TargetScope::NoTarget)
}

/// The outside folders eligible for a read grant, independent of stored rules.
pub fn read_grant_folders(
    roots: &ScopeRoots<'_>,
    folders: &FolderRoots<'_>,
    base: &Path,
    targets: &[&str],
) -> Vec<PathBuf> {
    let roots = ScopeRoots {
        allowed_folders: &[],
        ..*roots
    };
    let mut grants = Vec::new();
    for target in targets {
        match classify_targets(&roots, base, &[target]) {
            TargetScope::ProjectFolder => continue,
            TargetScope::Outside => {}
            _ => return Vec::new(),
        }
        let Ok(path) = butler_platform::tool_paths::parse(base, target) else {
            return Vec::new();
        };
        let Ok(absolute) = lexical_absolute(&base.join(path)) else {
            return Vec::new();
        };
        let real = realpath_or_nearest(&absolute);
        let folder = if real.is_dir() {
            real.as_path()
        } else if let Some(parent) = real.parent() {
            parent
        } else {
            return Vec::new();
        };
        let Ok(folder) = allowed_folder(&folder.to_string_lossy(), folders) else {
            return Vec::new();
        };
        if !grants.contains(&folder) {
            grants.push(folder);
        }
    }
    grants
}

/// [`read_grant_folders`] for a write or command grant: empty unless every folder passes [`change_folder`].
pub fn change_grant_folders(
    roots: &ScopeRoots<'_>,
    folders: &FolderRoots<'_>,
    base: &Path,
    targets: &[&str],
) -> Vec<PathBuf> {
    let grants = read_grant_folders(roots, folders, base, targets);
    if grants
        .iter()
        .all(|folder| change_folder(&folder.to_string_lossy(), folders).as_ref() == Ok(folder))
    {
        grants
    } else {
        Vec::new()
    }
}

/// [`classify_targets`] for a command. A command may read below a folder it
/// names or runs in without naming what it reads, so a target that contains
/// Butler's data or an existing credential store is protected even inside a
/// consented folder.
pub fn classify_command_targets(
    roots: &ScopeRoots<'_>,
    base: &Path,
    targets: &[&str],
) -> TargetScope {
    let scope = classify_targets(roots, base, targets);
    if !matches!(
        scope,
        TargetScope::ProjectFolder | TargetScope::AllowedFolder
    ) {
        return scope;
    }
    let inventory = butler_platform::secure_fs::SecretInventory::cached(roots.butler_data);
    let carved: Vec<_> = inventory
        .paths()
        .iter()
        .filter(|root| std::fs::symlink_metadata(root).is_ok())
        .map(|root| realpath_or_nearest(root))
        .chain(std::iter::once(realpath_or_nearest(roots.butler_data)))
        .collect();
    let reaches = targets.iter().any(|target| {
        butler_platform::tool_paths::parse(base, target)
            .ok()
            .and_then(|target| lexical_absolute(&base.join(target)).ok())
            .is_some_and(|absolute| {
                let real = realpath_or_nearest(&absolute);
                carved.iter().any(|root| path_is_within(root, &real))
            })
    });
    if reaches {
        TargetScope::Protected
    } else {
        scope
    }
}

/// How a file tool should spell `requested` so the access check, the
/// approval card and the operation name the place the OS reaches, resolved
/// as [`classify`] resolves it: relative to `root` when it really lies inside
/// though spelled another way (another spelling of the root, a link into
/// it), or the real absolute path when a link or alias leads somewhere other
/// than its spelling says. None when the spelling already names that place
/// (an in-folder path stays as written) or the path does not parse.
pub fn real_target(root: &Path, requested: &str) -> Option<PathBuf> {
    let lexical = butler_platform::tool_paths::resolve(root, requested).ok()?;
    let real = realpath_or_nearest(&lexical);
    let root_real = realpath_or_nearest(root);
    if path_is_within(&real, &root_real) {
        // An ambiguous spelling stays as written: classification keeps it
        // outside rather than trusting its containment.
        if ambiguous_path(&lexical)
            || path_is_within(&lexical, &butler_platform::tool_paths::lexical(root))
        {
            return None;
        }
        let relative = inside_relative(&root_real, &real)?;
        return Some(if relative.as_os_str().is_empty() {
            PathBuf::from(".")
        } else {
            relative
        });
    }
    (real != lexical).then_some(real)
}
fn classify(
    roots: &ScopeRoots<'_>,
    base: &Path,
    target: &str,
    project: Option<&Path>,
    allowed: &[PathBuf],
    data: &Path,
) -> TargetScope {
    let Ok(target) = butler_platform::tool_paths::parse(base, target) else {
        return TargetScope::Outside;
    };
    let Ok(absolute) = lexical_absolute(&base.join(target)) else {
        return TargetScope::Outside;
    };
    if ambiguous_path(&absolute) {
        return TargetScope::Outside;
    }
    // Only the stored spelling shown in the prompt grants attachment access.
    // Resolving links here would let a mutable alias inherit uncontained reads.
    if roots.attachments.iter().any(|path| {
        *path == absolute
            && std::fs::symlink_metadata(path).is_ok_and(|metadata| {
                metadata.is_file() && !butler_platform::secure_fs::has_other_links(path, &metadata)
            })
    }) {
        return TargetScope::Attachment;
    }
    let real = realpath_or_nearest(&absolute);
    let inventory = butler_platform::secure_fs::SecretInventory::cached(roots.butler_data);
    if inventory.protects_path(&absolute)
        || inventory.protects_path(&real)
        || std::fs::metadata(&real).is_ok_and(|meta| inventory.protects_metadata(&meta))
    {
        return TargetScope::Protected;
    }
    let project = project.filter(|root| path_is_within(&real, root));
    // Butler-managed workspaces can live under the data directory. Only
    // the already-consented workspace carries that scope into the data tree.
    if (project.is_none() && path_is_within(&real, data))
        || roots
            .installation_root
            .is_some_and(|root| path_is_within(&real, &realpath_or_nearest(root)))
        || roots
            .protected_ledger_roots
            .iter()
            .any(|root| path_is_within(&real, &realpath_or_nearest(root)))
    {
        return TargetScope::Protected;
    }
    let (project, scope) = if let Some(project) = project {
        (project, TargetScope::ProjectFolder)
    } else if let Some(folder) = allowed.iter().find(|root| path_is_within(&real, root)) {
        (folder.as_path(), TargetScope::AllowedFolder)
    } else {
        return TargetScope::Outside;
    };
    if inside_relative(project, &real).is_none_or(|rel| looks_sensitive(&rel.to_string_lossy()))
        || protected_path(project, &real, roots.protected_ledger_roots)
        // A hard link may alias a file outside the project (for example a
        // key linked in by a command); treat it like the outside original.
        || std::fs::symlink_metadata(&real)
            .is_ok_and(|metadata| butler_platform::secure_fs::has_other_links(&real, &metadata))
    {
        TargetScope::Protected
    } else {
        scope
    }
}

/// The root a contained file tool opens `requested` under: the session
/// workspace when the path lies in it, otherwise the narrowest consented
/// folder that holds it. The path is compared as written, never resolved
/// again here: write and edit paths are spelled as their real place before
/// admission ([`real_target`]), so for them this is the folder admission
/// covered, and a link swapped in since then is refused by the guard under
/// that folder instead of moving the target into another folder.
pub fn contained_target<'a>(
    root: &'a Path,
    requested: &str,
    folders: &'a [PathBuf],
) -> (&'a Path, String) {
    if folders.is_empty() {
        return (root, requested.to_owned());
    }
    if let Ok(path) = butler_platform::tool_paths::resolve(root, requested)
        && !path_is_within(&path, root)
        && !path_is_within(&path, &realpath_or_nearest(root))
        && let Some((folder, _)) = folders
            .iter()
            .filter_map(|folder| {
                canonicalize(folder)
                    .ok()
                    .filter(|real| path_is_within(&path, real))
                    .map(|real| (folder, real.components().count()))
            })
            .max_by_key(|(_, depth)| *depth)
    {
        return (folder, path.to_string_lossy().into_owned());
    }
    (root, requested.to_owned())
}
