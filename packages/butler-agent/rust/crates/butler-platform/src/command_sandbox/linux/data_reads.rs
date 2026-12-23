//! Butler's data folder for a contained command, in the macOS order
//! (`deny_butler_data`): (1) deny the folder; (3) allow its readable folders
//! back; (4) allow admitted roots strictly inside it; (5) deny the re-denied
//! folders and the App profiles again. Landlock is allow-only: the complement
//! walk re-grants each admitted root that overlaps a denied one, minus the
//! denied paths that do not contain it. Individual attachments are granted
//! read-only after the complement walk.
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use landlock::{AccessFs, PathBeneath, RulesetCreated, RulesetCreatedAttr};
use rustix::{
    fs::{FileType, Mode, OFlags, fstat, open},
    io::Errno,
};

use super::super::{Invocation, SandboxError};

/// Adds the data policy to a command's read denials and admitted roots. An
/// admitted root equal to the data folder is dropped: only its readable
/// folders are re-granted (a root strictly inside it stays).
fn data_reads(
    environment: &HashMap<String, String>,
    denied: &mut Vec<PathBuf>,
    allowed: &mut Vec<PathBuf>,
) -> Vec<PathBuf> {
    let policy = super::super::credentials::data_read_policy(environment);
    let Some(data) = policy.data else {
        return Vec::new();
    };
    let real =
        |path: &Path| crate::secure_fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let real_data = real(&data);
    allowed.retain(|root| real(root) != real_data);
    denied.push(data);
    denied.extend(policy.redenied);
    denied.extend(policy.app_profiles);
    allowed.extend(policy.readable.into_iter().filter(|path| path.exists()));
    policy.message_files.map_or_else(Vec::new, |folder| {
        policy
            .attachments
            .iter()
            .map(|id| folder.join(id))
            .collect()
    })
}

/// The helper invocation that installs `policy`, with Butler's data policy
/// added, and then runs `invocation`. Attachment paths go in separate
/// arguments because a single argument (the policy JSON) is limited to 128 KiB.
pub(super) fn helper_invocation(
    mut policy: super::Policy,
    environment: &HashMap<String, String>,
    invocation: Invocation,
    unavailable: SandboxError,
) -> Result<Invocation, SandboxError> {
    let files = data_reads(environment, &mut policy.denied, &mut policy.allowed);
    let mut arguments = vec!["--policy".into(), serde_json::to_string(&policy)?];
    arguments.extend(files.iter().map(|path| path.to_string_lossy().into_owned()));
    arguments.extend(["--".into(), invocation.program]);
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

pub(super) fn attachment_arguments(
    arguments: &mut impl Iterator<Item = String>,
) -> Result<Vec<PathBuf>, super::Error> {
    let mut files = Vec::new();
    for argument in arguments {
        if argument == "--" {
            return Ok(files);
        }
        files.push(PathBuf::from(argument));
    }
    Err("missing command separator".into())
}

pub(super) fn grant_attachments(
    rules: &mut RulesetCreated,
    files: &[PathBuf],
) -> Result<(), super::Error> {
    for file in files {
        let mut sidecar = file.as_os_str().to_os_string();
        sidecar.push(".txt");
        for path in [file.as_path(), Path::new(&sidecar)] {
            let fd = match open(
                path,
                OFlags::PATH | OFlags::CLOEXEC | OFlags::NOFOLLOW,
                Mode::empty(),
            ) {
                Ok(fd) => fd,
                Err(Errno::NOENT | Errno::ACCESS | Errno::LOOP) => continue,
                Err(error) => return Err(error.into()),
            };
            if FileType::from_raw_mode(fstat(&fd)?.st_mode) == FileType::RegularFile {
                rules.add_rule(PathBeneath::new(fd, AccessFs::ReadFile))?;
            }
        }
    }
    Ok(())
}
