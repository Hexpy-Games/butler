use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use landlock::{ABI, Access, AccessFs, RulesetCreated};

use super::super::super::secret_name;
use super::super::{Error, Policy};
use super::{Denied, execution_denials, grant_complement, project_secrets};

pub(in super::super) fn project_write(
    rules: &mut RulesetCreated,
    policy: &Policy,
    withheld: Option<&[PathBuf]>,
    mounts: &HashMap<PathBuf, u64>,
) -> Result<(), Error> {
    let root = policy.project.as_deref().ok_or("missing project")?;
    let rights = AccessFs::from_all(ABI::V3) & !(AccessFs::MakeChar | AccessFs::MakeBlock);
    let deny_execute = execution_denials()?;
    if let Some(withheld) = withheld {
        let extra = policy.extra.iter().map(PathBuf::as_path);
        for root in std::iter::once(root).chain(extra.filter(|path| *path != root)) {
            let paths = withheld
                .iter()
                .filter(|path| !root.starts_with(path))
                .cloned()
                .collect();
            let denied = Denied::new(paths, &[], mounts);
            grant_complement(rules, root, &denied, &deny_execute, rights)?;
        }
    } else {
        // Tier L root: create and write only; delete, rename and reads follow the per-entry rules.
        let data = policy.write_denied.iter().filter(|path| {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            !policy.secrets.contains(path) && !secret_name(&name)
        });
        let protected = policy.credentials.iter().chain(data).cloned().collect();
        let remove = AccessFs::RemoveFile | AccessFs::RemoveDir;
        let write = rights & !(AccessFs::from_read(ABI::V3) | AccessFs::Refer | remove);
        let protected = Denied::new(protected, &deny_execute, mounts);
        grant_complement(rules, root, &protected, &deny_execute, write)?;
        let mut blocked = [&policy.write_denied[..], &policy.credentials].concat();
        blocked.extend(project_secrets(root)?);
        let blocked = Denied::new(blocked.into_iter().collect(), &deny_execute, mounts);
        for entry in std::fs::read_dir(root)? {
            let entry = entry?;
            let kind = entry.file_type()?;
            if kind.is_dir() || kind.is_file() {
                grant_complement(rules, &entry.path(), &blocked, &deny_execute, rights)?;
            }
        }
    }
    // Scratch is an explicit exception to private data-root exclusion, but never to credential
    // roots or existing project secret targets. REFER is withheld everywhere else. Denials are
    // alias-closed: a secret symlink's target is denied too, and it is kept out of scratch even
    // when its own name looks ordinary.
    let under_scratch = |path: &Path| policy.writable.iter().any(|root| path.starts_with(root));
    let mut scratch_denied: BTreeSet<_> = policy.credentials.iter().cloned().collect();
    scratch_denied.extend(
        policy
            .denied
            .iter()
            .filter(|path| {
                withheld.is_none()
                    || !(path.starts_with(root)
                        || policy.extra.iter().any(|root| path.starts_with(root)))
            })
            .filter(|path| {
                path.file_name()
                    .is_some_and(|name| secret_name(&name.to_string_lossy()))
                    || under_scratch(path)
            })
            .cloned(),
    );
    scratch_denied.extend(
        withheld
            .unwrap_or_default()
            .iter()
            .filter(|path| under_scratch(path))
            .cloned(),
    );
    let scratch = Denied::new(scratch_denied, &deny_execute, mounts);
    for path in &policy.writable {
        grant_complement(rules, path, &scratch, &deny_execute, rights)?;
    }
    Ok(())
}
