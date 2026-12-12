use butler_platform::secure_fs::Canonical as _;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::{Read, Write};
use std::path::Path;

use butler_platform::secure_fs::{self, AnchoredDir, FileMode, Missing, Writability};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use super::contracts::{CommitObserver, CommittedFile, GuardedPath, MutationFailure};
use super::{diff, failure};

use super::super::file_timing::Timing;

pub(super) struct Snapshot {
    pub path: GuardedPath,
    pub exists: bool,
    pub bytes: Vec<u8>,
    pub sha256: Option<String>,
    /// The file's permission mode, on hosts that have them.
    pub mode: Option<FileMode>,
}

pub(super) struct Prepared {
    pub before: Snapshot,
    pub data: Vec<u8>,
}

pub(super) fn sha256(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

/// Whether a write may create a missing parent directory.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Parent {
    MustExist,
    CreateMissing,
}

/// Whether replacing an existing file requires the caller's expected digest.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Replacement {
    Unguarded,
    RequiresExpectedDigest,
}

pub(super) fn observe(path: GuardedPath, parent: Parent) -> Result<Snapshot, MutationFailure> {
    if parent == Parent::MustExist {
        check_parent(&path)?;
    }
    let metadata = match fs::symlink_metadata(&path.absolute) {
        Ok(metadata) => Some(metadata),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => {
            return Err(failure::io(
                "observe_metadata",
                Some(path.public.clone()),
                &error,
            ));
        }
    };
    let Some(metadata) = metadata else {
        return Ok(Snapshot {
            path,
            exists: false,
            bytes: Vec::new(),
            sha256: None,
            mode: None,
        });
    };
    if !metadata.file_type().is_file() {
        return Err(failure::new(
            Some(path.public.clone()),
            "target_not_regular_file",
        ));
    }
    let mut file = match &path.read_scope {
        Some(scope) => super::super::contained_reader::open(
            &scope.0,
            &path.absolute.to_string_lossy(),
            super::super::PathForm::Contained,
            &scope.1,
        ),
        None => fs::File::open(&path.absolute),
    }
    .map_err(|error| failure::io("observe_read", Some(path.public.clone()), &error))?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)
        .map_err(|error| failure::io("observe_read", Some(path.public.clone()), &error))?;
    let mode = secure_fs::file_mode(&metadata);
    Ok(Snapshot {
        sha256: Some(sha256(&bytes)),
        path,
        exists: true,
        bytes,
        mode,
    })
}

pub(super) fn prepare(
    snapshot: Snapshot,
    data: Vec<u8>,
    expected_sha256: Option<&str>,
    replacement: Replacement,
) -> Result<Prepared, MutationFailure> {
    prepare_guard(&snapshot, expected_sha256, replacement)?;
    Ok(Prepared {
        before: snapshot,
        data,
    })
}

pub(super) fn prepare_guard(
    snapshot: &Snapshot,
    expected_sha256: Option<&str>,
    replacement: Replacement,
) -> Result<(), MutationFailure> {
    if snapshot.exists {
        if replacement == Replacement::RequiresExpectedDigest && expected_sha256.is_none() {
            return Err(failure::new(
                Some(snapshot.path.public.clone()),
                "expected_sha256_required",
            ));
        }
        if expected_sha256.is_some_and(|expected| snapshot.sha256.as_deref() != Some(expected)) {
            let mut failure = failure::new(
                Some(snapshot.path.public.clone()),
                "expected_sha256_mismatch",
            );
            failure.before_sha256 = snapshot.sha256.clone();
            failure.expected_sha256 = expected_sha256.map(str::to_owned);
            return Err(failure);
        }
    } else if let Some(expected) = expected_sha256 {
        let mut failure = failure::new(
            Some(snapshot.path.public.clone()),
            "expected_sha256_on_missing_file",
        );
        failure.expected_sha256 = Some(expected.to_owned());
        return Err(failure);
    }
    Ok(())
}

/// Creates the missing parent directories below the admitted root, never through a link.
pub(super) fn ensure_parent(prepared: &Prepared) -> Result<(), MutationFailure> {
    anchor(&prepared.before.path, Missing::Create)
        .map_err(|error| parent_failure(&prepared.before.path.public, &error))?;
    check_parent(&prepared.before.path)
}

/// The directory a commit happens in: the parent the guard admitted, reached
/// from the guard's root without following links. An approved path outside any
/// contained root starts at its canonical parent's nearest existing directory.
fn anchor(path: &GuardedPath, missing: Missing) -> std::io::Result<AnchoredDir> {
    let parent = path
        .real
        .parent()
        .ok_or_else(|| std::io::Error::other("target has no parent"))?;
    let base = match &path.read_scope {
        Some(scope) => scope.0.as_path(),
        None => parent
            .ancestors()
            .find(|dir| dir.is_dir())
            .unwrap_or(parent),
    };
    // The guard admitted the path with this comparison (path_compare.rs:6-17).
    // On Windows it ignores case and the `\\?\` prefix that dunce keeps only on
    // paths over MAX_PATH; on Unix it is strip_prefix.
    let relative = secure_fs::relative_path(parent, base)
        .ok_or_else(|| std::io::Error::other("target left its root"))?;
    AnchoredDir::open(base, &relative, missing)
}

fn check_parent(path: &GuardedPath) -> Result<(), MutationFailure> {
    let Some(parent) = path.absolute.parent() else {
        return Err(failure::new(Some(path.public.clone()), "io_error"));
    };
    let metadata = fs::metadata(parent).map_err(|error| parent_failure(&path.public, &error))?;
    if !metadata.is_dir() {
        return Err(failure::new(
            Some(path.public.clone()),
            "parent_directory_missing",
        ));
    }
    check_writable_parent(parent, &path.public)?;
    Ok(())
}

fn check_writable_parent(parent: &Path, public: &str) -> Result<(), MutationFailure> {
    match secure_fs::directory_writability(parent) {
        Writability::Writable => Ok(()),
        Writability::Missing => Err(failure::new(
            Some(public.to_owned()),
            "parent_directory_missing",
        )),
        Writability::Denied => Err(failure::new(
            Some(public.to_owned()),
            "parent_directory_unwritable",
        )),
        Writability::Unknown => Err(failure::new(Some(public.to_owned()), "io_error")),
    }
}

pub(super) fn ensure_existing_parent(path: &GuardedPath) -> Result<(), MutationFailure> {
    check_parent(path)
}

fn parent_failure(path: &str, error: &std::io::Error) -> MutationFailure {
    failure::record_io("parent", error);
    let kind = match error.kind() {
        std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory => {
            "parent_directory_missing"
        }
        std::io::ErrorKind::PermissionDenied => "parent_directory_unwritable",
        _ => "io_error",
    };
    failure::new(Some(path.to_owned()), kind)
}

pub(super) fn commit(
    prepared: Prepared,
    observer: &dyn CommitObserver,
) -> Result<CommittedFile, MutationFailure> {
    verify_unchanged(&prepared)?;
    let dir = anchor(&prepared.before.path, Missing::Refuse).map_err(|error| {
        failure::record_io("anchor", &error);
        let public = Some(prepared.before.path.public.clone());
        if error.kind() == std::io::ErrorKind::PermissionDenied {
            return failure::new(public, "permission_denied");
        }
        let mut conflict = failure::new(public, "external_change_conflict");
        conflict.before_sha256 = prepared.before.sha256.clone();
        conflict
    })?;
    observer.before_replace(&prepared.before.path.absolute);
    let name = prepared
        .before
        .path
        .absolute
        .file_name()
        .unwrap_or_default()
        .to_os_string();
    let temporary = OsString::from(format!(
        "{}.butler-{}-{}.tmp",
        name.to_string_lossy(),
        std::process::id(),
        Uuid::new_v4()
    ));
    let result = atomic_replace(&prepared, &dir, &name, &temporary, observer);
    let cleanup_failed = match result {
        Ok(value) => value,
        Err(error) => {
            let _ = dir.remove_file(&temporary);
            return Err(error);
        }
    };
    let detail = diff::changed_file(
        &prepared.before.path.public,
        &prepared.before.bytes,
        &prepared.data,
        prepared.before.origin(),
    );
    Ok(CommittedFile {
        path: prepared.before.path.public,
        created: !prepared.before.exists,
        bytes: prepared.data.len(),
        before_sha256: prepared.before.sha256,
        after_sha256: sha256(&prepared.data),
        cleanup_failed,
        changed_file: detail,
    })
}

/// Whether the target's folder still resolves to where the path guard admitted it.
/// The commit itself is anchored ([`anchor`]); this reports a moved parent as an
/// external change instead of writing into a folder the path no longer names.
fn parent_moved(path: &GuardedPath) -> bool {
    match (path.absolute.parent(), path.real.parent()) {
        (Some(parent), Some(admitted)) => parent.canonical().map_or(true, |current| {
            secure_fs::path_key(&current) != secure_fs::path_key(admitted)
        }),
        _ => true,
    }
}

fn verify_unchanged(prepared: &Prepared) -> Result<(), MutationFailure> {
    let path = prepared.before.path.public.clone();
    if parent_moved(&prepared.before.path) {
        let mut conflict = failure::new(Some(path), "external_change_conflict");
        conflict.before_sha256 = prepared.before.sha256.clone();
        return Err(conflict);
    }
    let current = observe(
        GuardedPath {
            read_scope: prepared.before.path.read_scope.clone(),
            public: path.clone(),
            absolute: prepared.before.path.absolute.clone(),
            real: prepared.before.path.real.clone(),
        },
        Parent::MustExist,
    );
    let current = match current {
        Ok(value) => value,
        Err(error) if matches!(error.error, "not_found" | "target_not_regular_file") => {
            let mut conflict = failure::new(Some(path), "external_change_conflict");
            conflict.before_sha256 = prepared.before.sha256.clone();
            return Err(conflict);
        }
        Err(error) => return Err(error),
    };
    if prepared.before.exists != current.exists
        || prepared.before.sha256 != current.sha256
        || prepared.before.mode != current.mode
    {
        let mut conflict = failure::new(Some(path), "external_change_conflict");
        conflict.before_sha256 = prepared.before.sha256.clone();
        conflict.current_sha256 = current.sha256;
        return Err(conflict);
    }
    Ok(())
}

fn atomic_replace(
    prepared: &Prepared,
    dir: &AnchoredDir,
    name: &OsStr,
    temporary: &OsStr,
    observer: &dyn CommitObserver,
) -> Result<bool, MutationFailure> {
    let timing = Timing::new("file_replace");
    write_temporary(prepared, dir, temporary, observer)
        .map_err(|error| mutation_io(prepared, &dir.path().join(temporary), &error))?;
    timing.mark("temporary_synced");
    verify_unchanged(prepared)?;
    timing.mark("unchanged_verified");
    let mut retry_failure = None;
    let mut before_retry = || {
        verify_unchanged(prepared).map_err(|failure| {
            retry_failure = Some(failure);
            std::io::Error::other("replacement snapshot changed")
        })
    };
    publish_temporary(prepared, dir, name, temporary, observer, &mut before_retry).map_err(
        |error| {
            retry_failure
                .unwrap_or_else(|| mutation_io(prepared, &dir.path().join(temporary), &error))
        },
    )
}

fn write_temporary(
    prepared: &Prepared,
    dir: &AnchoredDir,
    temporary: &OsStr,
    observer: &dyn CommitObserver,
) -> std::io::Result<()> {
    let timing = Timing::new("file_temporary");
    let mut file = dir
        .create_new(temporary, prepared.before.mode)
        .map_err(|error| failure::inspect_io("temporary_open", error))?;
    timing.mark("temporary_opened");
    file.write_all(&prepared.data)
        .map_err(|error| failure::inspect_io("temporary_write", error))?;
    timing.mark("temporary_written");
    let result = observer
        .sync_temporary(&file)
        .map_err(|error| failure::inspect_io("temporary_sync", error));
    timing.mark("fsync_finished");
    result
}

fn publish_temporary(
    prepared: &Prepared,
    dir: &AnchoredDir,
    name: &OsStr,
    temporary: &OsStr,
    observer: &dyn CommitObserver,
    before_retry: &mut dyn FnMut() -> std::io::Result<()>,
) -> std::io::Result<bool> {
    if prepared.before.exists {
        dir.replace(temporary, name, before_retry)
            .map_err(|error| failure::inspect_io("rename", error))?;
        Ok(false)
    } else {
        match observer.link(dir, temporary, name) {
            Ok(()) => {}
            Err(error) if secure_fs::hard_link_unsupported(&error) => {
                let mut destination = dir.create_new(name, prepared.before.mode)?;
                destination.write_all(&prepared.data)?;
                destination.sync_all()?;
            }
            Err(error) => return Err(failure::inspect_io("link", error)),
        }
        observer.after_link(&dir.path().join(temporary));
        Ok(dir.remove_file(temporary).is_err())
    }
}

fn mutation_io(prepared: &Prepared, temporary: &Path, error: &std::io::Error) -> MutationFailure {
    let code = if !prepared.before.exists && error.kind() == std::io::ErrorKind::AlreadyExists {
        "external_change_conflict"
    } else if error.kind() == std::io::ErrorKind::PermissionDenied {
        "permission_denied"
    } else {
        "io_error"
    };
    failure::record_io("publication", error);
    failure::attributes("destination", &prepared.before.path.absolute);
    failure::attributes("temporary", temporary);
    failure::new(Some(prepared.before.path.public.clone()), code)
}

impl Snapshot {
    /// Whether the committed file existed before the commit.
    fn origin(&self) -> diff::FileOrigin {
        if self.exists {
            diff::FileOrigin::Existing
        } else {
            diff::FileOrigin::Created
        }
    }
}
