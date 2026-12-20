//! Per-scenario sandbox: installation root, data dir `D`, workspace `W`, and a
//! private `HOME` so the owner's `~/.butler` and `~/.codex` are
//! never read or written.

use butler_platform::secure_fs::Canonical as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use super::binary::{agent_binary, require_fixtures, resource_source};
mod retention;
use super::installation::{self, Access};
use super::{HarnessError, harness_error};
pub use retention::FAILURE_LIMIT;

pub struct Sandbox {
    pub root: PathBuf,
    pub install: PathBuf,
    pub binary: PathBuf,
    pub resources: PathBuf,
    pub data: PathBuf,
    pub workspace: PathBuf,
    pub home: PathBuf,
    pub logs: PathBuf,
    directory: retention::Directory,
    _installation_lock: Option<fs::File>,
}

impl Sandbox {
    /// Creates a fresh sandbox under the system temp dir. The directory is
    /// removed on success; the last five failures are retained and printed.
    pub fn new(scenario: &str) -> Result<Self, HarnessError> {
        Self::allocate(scenario, None, Access::Immutable)
    }

    /// Declare installation writes before allocation; no shared inode is writable.
    pub fn mutates_installation(scenario: &str) -> Result<Self, HarnessError> {
        Self::allocate(scenario, None, Access::Mutable)
    }

    /// The caller keeps this immutable installation alive through all children.
    pub fn with_installation(scenario: &str, installation: &Self) -> Result<Self, HarnessError> {
        Self::allocate(scenario, Some(installation), Access::Immutable)
    }

    fn allocate(
        scenario: &str,
        installation: Option<&Self>,
        access: Access,
    ) -> Result<Self, HarnessError> {
        let base = std::env::temp_dir().join("butler-e2e");
        fs::create_dir_all(&base)?;
        // Canonical path: macOS temp dirs are symlinks, and the product resolves them.
        let base = base.canonical()?;
        let (root, owner_lock) = {
            let _lock = retention::lock(&base)?;
            retention::sweep(&base);
            create_root(&base, scenario)?
        };
        let directory = retention::Directory {
            path: root.clone(),
            success: Default::default(),
            owner_lock: Some(owner_lock),
        };
        let (install, resources, binary, installation_lock) =
            if let Some(installation) = installation {
                (
                    installation.install.clone(),
                    installation.resources.clone(),
                    installation.binary.clone(),
                    None,
                )
            } else {
                prepare_installation(&root, access)?
            };
        let sandbox = Self {
            data: root.join("data"),
            workspace: root.join("workspace"),
            home: root.join("home"),
            logs: root.join("logs"),
            root,
            install,
            binary,
            resources,
            directory,
            _installation_lock: installation_lock,
        };
        for dir in [
            &sandbox.data,
            &sandbox.workspace,
            &sandbox.logs,
            &sandbox.home,
        ] {
            fs::create_dir_all(dir)?;
        }
        for (_, path) in
            butler_platform::process_control::fixture_profile_environment(&sandbox.home)
        {
            fs::create_dir_all(path)?;
        }
        Ok(sandbox)
    }

    /// Call only after every assertion and fallible teardown has succeeded.
    pub fn mark_success(&mut self) {
        self.directory.success.store(true, Ordering::Relaxed);
    }

    /// Set once [`Sandbox::mark_success`] has run; agents read it on drop.
    pub(crate) fn success_flag(&self) -> Arc<AtomicBool> {
        self.directory.success.clone()
    }

    /// A chat's own working folder (created), where its relative paths resolve.
    pub fn chat_folder(&self, chat: &str) -> std::io::Result<PathBuf> {
        let folder = butler_turn::workspace::chat_folder(&self.data, chat);
        fs::create_dir_all(&folder)?;
        Ok(folder)
    }

    /// Byte-level snapshot of the installation dir (relative path, size, hash)
    /// used to prove the product never writes into it.
    pub fn installation_fingerprint(&self) -> Result<Vec<(String, u64, String)>, HarnessError> {
        let mut entries = Vec::new();
        fingerprint(&self.install, &self.install, &mut entries)?;
        entries.sort();
        Ok(entries)
    }
}

fn prepare_installation(
    root: &Path,
    access: Access,
) -> Result<(PathBuf, PathBuf, PathBuf, Option<fs::File>), HarnessError> {
    if access == Access::Immutable && installation::SHARED {
        let (install, resources, binary, lock) = installation::snapshot::prepare()?.share()?;
        if !install.with_extension("fixtures").is_file()
            && !super::config::flag("BUTLER_E2E_WITHOUT_FIXTURES")
        {
            require_fixtures(&binary).map_err(harness_error)?;
        }
        return Ok((install, resources, binary, Some(lock)));
    }
    let install = root.join("install");
    let resources = install.join("resources");
    let binary = install
        .join("bin")
        .join(format!("butler-agent{}", std::env::consts::EXE_SUFFIX));
    if access == Access::Immutable
        && butler_platform::command_sandbox::FixtureInstallation::HARD_LINKS
    {
        let snapshot = installation::snapshot::prepare()?;
        snapshot.install(&install)?;
        return Ok((install, resources, binary, None));
    }
    fs::create_dir_all(install.join("bin"))?;
    // Writable installations and hosts without safe hard links use private copies.
    let source = agent_binary()?;
    installation::install(&source, &binary, access).map_err(|error| {
        harness_error(format!(
            "copy E2E agent {} to {}: {error}",
            source.display(),
            binary.display()
        ))
    })?;
    if let Some(helper) = butler_platform::command_sandbox::FixtureInstallation::command_helper() {
        let source = source.with_file_name(helper);
        installation::install(&source, &binary.with_file_name(helper), access)?;
    }
    let source = resource_source();
    installation::install_tree(&source, &resources, access).map_err(|error| {
        harness_error(format!(
            "copy E2E resources {} to {}: {error}",
            source.display(),
            resources.display()
        ))
    })?;
    fs::create_dir_all(resources.join("app-client/dist"))?;
    let index = resources.join("app-client/dist/index.html");
    if !index.exists() {
        fs::write(&index, "<!doctype html><title>e2e</title>")?;
    }
    if access == Access::Immutable {
        let mut permissions = fs::metadata(&index)?.permissions();
        permissions.set_readonly(true);
        fs::set_permissions(&index, permissions)?;
    }
    Ok((install, resources, binary, None))
}

fn create_root(base: &Path, scenario: &str) -> Result<(PathBuf, fs::File), HarnessError> {
    for _ in 0..16 {
        let root = base.join(format!(
            "{}-{}",
            scenario.to_lowercase(),
            uuid::Uuid::new_v4().simple()
        ));
        match fs::create_dir(&root) {
            Ok(()) => {
                let owner_lock = fs::File::create_new(root.join(".owner.lock"))?;
                owner_lock.lock()?;
                return Ok((root, owner_lock));
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error.into()),
        }
    }
    Err(harness_error(
        "could not allocate a unique E2E sandbox directory",
    ))
}

pub fn copy_tree(from: &Path, to: &Path) -> Result<(), HarnessError> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        let kind = entry.file_type()?;
        if kind.is_dir() {
            copy_tree(&entry.path(), &target)?;
        } else if kind.is_file() {
            fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

fn fingerprint(
    root: &Path,
    dir: &Path,
    out: &mut Vec<(String, u64, String)>,
) -> Result<(), HarnessError> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let relative = path
            .strip_prefix(root)
            .unwrap_or(&path)
            .display()
            .to_string();
        if entry.file_type()?.is_dir() {
            out.push((format!("{relative}/"), 0, String::new()));
            fingerprint(root, &path, out)?;
        } else {
            let metadata = entry.metadata()?;
            // Large files (the linked binary) are compared by size and mtime.
            let digest = if metadata.len() > 8 * 1024 * 1024 {
                format!("{:?}", metadata.modified().ok())
            } else {
                super::sha256_hex(&fs::read(&path)?)
            };
            out.push((relative, metadata.len(), digest));
        }
    }
    Ok(())
}
