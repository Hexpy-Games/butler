//! Butler's data folder for a contained command, in the macOS order
//! (`deny_butler_data`): (1) deny the folder; (3) allow its readable folders
//! back; (4) allow admitted roots strictly inside it; (5) deny the re-denied
//! folders and the App profiles again. Landlock is allow-only: the complement
//! walk re-grants each admitted root that overlaps a denied one, minus the
//! denied paths that do not contain it, which yields exactly this order.
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use super::super::{Invocation, SandboxError};

/// Adds the data policy to a command's read denials and admitted roots. An
/// admitted root equal to the data folder is dropped: only its readable
/// folders are re-granted (a root strictly inside it stays).
fn data_reads(
    environment: &HashMap<String, String>,
    denied: &mut Vec<PathBuf>,
    allowed: &mut Vec<PathBuf>,
) {
    let policy = super::super::credentials::data_read_policy(environment);
    let Some(data) = policy.data else {
        return;
    };
    let real =
        |path: &Path| crate::secure_fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let real_data = real(&data);
    allowed.retain(|root| real(root) != real_data);
    denied.push(data);
    denied.extend(policy.redenied);
    denied.extend(policy.app_profiles);
    allowed.extend(policy.readable.into_iter().filter(|path| path.exists()));
}

/// The helper invocation that installs `policy`, with Butler's data policy
/// added, and then runs `invocation`.
pub(super) fn helper_invocation(
    mut policy: super::Policy,
    environment: &HashMap<String, String>,
    invocation: Invocation,
    unavailable: SandboxError,
) -> Result<Invocation, SandboxError> {
    data_reads(environment, &mut policy.denied, &mut policy.allowed);
    let mut arguments = vec![
        "--policy".into(),
        serde_json::to_string(&policy)?,
        "--".into(),
        invocation.program,
    ];
    arguments.extend(invocation.arguments);
    Ok(Invocation {
        program: super::helper()
            .map_err(|_| unavailable)?
            .to_string_lossy()
            .into_owned(),
        arguments,
        ..Default::default()
    })
}
