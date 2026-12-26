//! Physical grant discovery and per-run policy files, off runtime workers.
mod tools;
use super::{Error, helper};
use crate::command_sandbox::{
    Invocation, SandboxError,
    mxc_policy::{WinPath, environment, policy::Plan},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::os::windows::fs::OpenOptionsExt;
use std::{
    collections::{BTreeMap, HashMap},
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

#[derive(Serialize, Deserialize)]
pub(super) struct PolicyFile {
    pub pid: u32,
    pub started: u64,
    pub data: PathBuf,
    pub project: PathBuf,
    pub scratch: PathBuf,
    pub git_settings: BTreeMap<String, String>,
    pub request: Value,
}
pub(super) fn physical(path: &Path) -> Result<WinPath, Error> {
    physical_for(path, "physical grant")
}
pub(super) fn physical_for(path: &Path, category: &str) -> Result<WinPath, Error> {
    resolve_physical(path).map_err(|error| {
        WinPath::rejection(&path.to_string_lossy(), category, &error.to_string()).into()
    })
}
fn resolve_physical(path: &Path) -> Result<WinPath, Error> {
    let final_path = crate::secure_fs::canonicalize(path)?;
    let normalized = WinPath::new(final_path.to_str().ok_or("non_unicode_path")?)?;
    // Case-sensitive Windows directories must never turn a grant or denial
    // into another entry when the portable comparison spelling is normalized.
    if !same_file::is_same_file(&final_path, normalized.as_str())? {
        return Err("ambiguous_final_path".into());
    }
    Ok(normalized)
}

pub(in crate::command_sandbox) fn invocation(
    invocation: Invocation,
    host: &HashMap<String, String>,
    root: &Path,
    extra_roots: &[&Path],
    writable: &[&Path],
    denied: &[&Path],
    toolchain_roots: Option<&crate::command_sandbox::ToolchainRoots>,
) -> Result<Invocation, SandboxError> {
    prepare(
        invocation,
        host,
        root,
        extra_roots,
        writable,
        denied,
        toolchain_roots,
        false,
    )
    .map_err(|e| sandbox_error(&e))
}

fn sandbox_error(e: &Error) -> SandboxError {
    if e.downcast_ref::<std::io::Error>()
        .is_some_and(|e| e.kind() == std::io::ErrorKind::WouldBlock)
    {
        SandboxError::ProjectWritePending
    } else {
        SandboxError::Filesystem(std::io::Error::other(e.to_string()))
    }
}

/// A read-only observation contained to `roots`; `roots[0]` contains the command cwd.
/// Nested roots collapse into the outer one; the outer root holding the cwd is mapped.
pub(in crate::command_sandbox) fn read_invocation(
    invocation: Invocation,
    host: &HashMap<String, String>,
    roots: &[&Path],
) -> Result<Invocation, SandboxError> {
    let outer: Vec<&Path> = roots
        .iter()
        .copied()
        .filter(|root| {
            !roots
                .iter()
                .any(|other| other != root && crate::secure_fs::path_is_within(root, other))
        })
        .collect();
    let first = roots.first().ok_or(SandboxError::ReadOnlyUnavailable)?;
    let primary = *outer
        .iter()
        .find(|root| crate::secure_fs::path_is_within(first, root))
        .ok_or(SandboxError::ReadOnlyUnavailable)?;
    let extra: Vec<&Path> = outer
        .iter()
        .copied()
        .filter(|root| *root != primary)
        .collect();
    let data = host
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case("BUTLER_DATA"))
        .map(|(_, value)| PathBuf::from(value))
        .ok_or(SandboxError::ReadOnlyUnavailable)?;
    let writable: Vec<PathBuf> = crate::command_sandbox::mxc_policy::policy::SCRATCH
        .iter()
        .map(|name| data.join(name))
        .collect();
    let mut secrets = Vec::new();
    for root in &outer {
        secrets.extend(super::ledger::secrets(root)?);
    }
    let writable: Vec<&Path> = writable.iter().map(PathBuf::as_path).collect();
    let secrets: Vec<&Path> = secrets.iter().map(PathBuf::as_path).collect();
    prepare(
        invocation, host, primary, &extra, &writable, &secrets, None, true,
    )
    .map_err(|e| sandbox_error(&e))
}

#[expect(
    clippy::too_many_arguments,
    reason = "writes and observations share one policy preparation"
)]
fn prepare(
    mut invocation: Invocation,
    host: &HashMap<String, String>,
    root: &Path,
    extra_roots: &[&Path],
    writable: &[&Path],
    denied: &[&Path],
    toolchain_roots: Option<&crate::command_sandbox::ToolchainRoots>,
    read_only: bool,
) -> Result<Invocation, Error> {
    let _phase = super::timing::Phase::start("prepare");
    super::super::cmd::inside_utf8_bootstrap(&mut invocation);
    let (mut env, data) = normalize_host_roots(host, writable)?;
    let project = physical_for(root, "project")?;
    let extra = extra_roots
        .iter()
        .map(|p| physical_for(p, "allowed folder"))
        .filter(|p| !matches!(p, Ok(path) if path == &project))
        .collect::<Result<Vec<_>, _>>()?;
    let discovery = super::timing::Phase::start("tool_discovery");
    let mut tools = tools::discover(&env, toolchain_roots)?;
    let outside = |path: &WinPath| {
        !project.is_within(path)
            && !extra
                .iter()
                .any(|root| root.is_within(path) || path.is_within(root))
    };
    tools.path.retain(outside);
    tools.readonly.retain(outside);
    drop(discovery);
    for key in ["CARGO_HOME", "RUSTUP_HOME"] {
        if let Some(value) = tools.environment.get(key) {
            env.insert(key.into(), value.clone());
        }
    }
    let credentials = environment::credential_roots(&env)?
        .into_iter()
        .filter(|p| Path::new(p.as_str()).exists())
        .map(|p| physical_for(Path::new(p.as_str()), "credential denial"))
        .collect::<Result<Vec<_>, _>>()?;
    let secrets = granted_denials(host, root, extra_roots, denied)?;
    let plan = Plan {
        project,
        extra,
        data: physical_for(&data, "BUTLER_DATA")?,
        host_environment: env.clone(),
        tools,
        secrets,
        credentials,
        attachments: attachment_grants(host)?,
        read_only,
    };
    check_scratch(writable, &plan)?;
    let helper = helper()?;
    super::drive::reconcile(&data)?;
    let (path, lease) = save_policy(&data, root, &env, &plan, &invocation)?;
    Ok(Invocation {
        shell_program: None,
        shell_script: None,
        lease: Some(lease),
        program: helper.to_string_lossy().into(),
        arguments: vec![
            "--policy-file".into(),
            path.to_string_lossy().into(),
            "--".into(),
            invocation.program,
        ]
        .into_iter()
        .chain(invocation.arguments)
        .collect(),
    })
}

/// Project secrets, and Butler data folders denied again where they fall
/// under a granted root: deniedPaths beats a readwrite ancestor.
fn granted_denials(
    host: &HashMap<String, String>,
    root: &Path,
    extra_roots: &[&Path],
    denied: &[&Path],
) -> Result<Vec<WinPath>, Error> {
    let granted =
        |p: &Path| p.starts_with(root) || extra_roots.iter().any(|root| p.starts_with(root));
    let mut secrets = denied
        .iter()
        .filter(|p| granted(p))
        .map(|p| physical_for(p, "project secret denial"))
        .collect::<Result<Vec<_>, _>>()?;
    let data = crate::command_sandbox::credentials::data_read_policy(host);
    for path in data.redenied.iter().chain(&data.app_profiles) {
        if path.exists() && granted(path) {
            secrets.push(physical_for(path, "data denial")?);
        }
    }
    Ok(secrets)
}

/// The conversation's attachment files and text sidecars that are regular
/// files directly in the attachment folder.
fn attachment_grants(host: &HashMap<String, String>) -> Result<Vec<WinPath>, Error> {
    let policy = crate::command_sandbox::credentials::data_read_policy(host);
    let Some(message_files) = policy.message_files.filter(|path| path.is_dir()) else {
        return Ok(Vec::new());
    };
    // An unusable attachment folder must not refuse commands either.
    let Ok(folder) = physical_for(&message_files, "attachment folder") else {
        return Ok(Vec::new());
    };
    let mut grants = Vec::new();
    for id in &policy.attachments {
        for name in [id.clone(), format!("{id}.txt")] {
            let path = message_files.join(&name);
            if !fs::symlink_metadata(&path).is_ok_and(|entry| entry.is_file()) {
                continue;
            }
            // One unreadable attachment must not refuse the chat's other commands.
            let Ok(grant) = physical_for(&path, "attachment") else {
                continue;
            };
            if grant == folder.join(&name)? {
                grants.push(grant);
            }
        }
    }
    Ok(grants)
}

/// The caller's writable roots must be exactly the plan's scratch roots.
fn check_scratch(writable: &[&Path], plan: &Plan) -> Result<(), Error> {
    if writable
        .iter()
        .map(|p| physical_for(p, "writable scratch"))
        .collect::<Result<Vec<_>, _>>()?
        != plan.scratch()?
    {
        return Err("unexpected_scratch_roots".into());
    }
    Ok(())
}

fn normalize_host_roots(
    host: &HashMap<String, String>,
    writable: &[&Path],
) -> Result<(BTreeMap<String, String>, PathBuf), Error> {
    let mut env: BTreeMap<String, String> = host
        .iter()
        .map(|(k, v)| (k.to_ascii_uppercase(), v.clone()))
        // Policy input only; a real `git.exe` limits one variable to 32,767 characters.
        .filter(|(k, _)| k != crate::data_paths::ATTACHMENT_IDS_ENV)
        .collect();
    let data = PathBuf::from(environment::get(&env, "BUTLER_DATA").ok_or("BUTLER_DATA required")?);
    for dir in writable {
        fs::create_dir_all(dir)?;
    }
    for key in [
        "SYSTEMROOT",
        "USERPROFILE",
        "APPDATA",
        "LOCALAPPDATA",
        "BUTLER_DATA",
        "CARGO_HOME",
        "RUSTUP_HOME",
    ] {
        if let Some(value) = env.get(key).filter(|s| !s.is_empty()).cloned() {
            physical_for(Path::new(&value), key)?;
            // Commands see these values; keep the real spelling. Comparisons normalize through WinPath.
            let real = crate::secure_fs::canonicalize(Path::new(&value))?;
            env.insert(key.into(), real.to_str().ok_or("non_unicode_path")?.into());
        }
    }
    Ok((env, data))
}
fn canonical_grants(request: &mut Value) -> Result<(), Error> {
    for field in ["readwritePaths", "readonlyPaths", "deniedPaths"] {
        let paths = request
            .get_mut("filesystem")
            .and_then(|v| v.get_mut(field))
            .and_then(Value::as_array_mut)
            .ok_or("invalid paths")?;
        let mut resolved = Vec::new();
        for path in paths.iter() {
            let path = Path::new(path.as_str().ok_or("invalid path")?);
            if path.exists() {
                resolved.push(serde_json::to_value(physical_for(path, field)?)?);
            } else if field == "readwritePaths" {
                return Err("writable grant missing".into());
            }
        }
        *paths = resolved;
    }
    Ok(())
}

fn save_policy(
    data: &Path,
    root: &Path,
    env: &BTreeMap<String, String>,
    plan: &Plan,
    invocation: &Invocation,
) -> Result<
    (
        PathBuf,
        std::sync::Arc<crate::command_sandbox::InvocationLease>,
    ),
    Error,
> {
    let timeout = environment::get(env, "BUTLER_COMMAND_TIMEOUT_MS")
        .ok_or("timeout required")?
        .parse()?;
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let id = format!(
        "{}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    );
    let directory = data.join(crate::data_paths::SANDBOX_POLICIES);
    fs::create_dir_all(&directory)?;
    let path = directory.join(format!("{id}.json"));
    let lease = super::recovery::claim(&path)?;
    let scratch = data.join(crate::data_paths::PROJECT_WRITE_TMP).join(&id);
    fs::create_dir(&scratch)?;
    let mut scratch_guard = ScratchGuard(Some(scratch.clone()));
    let mut request = plan.build(invocation, 'Z', timeout, &physical(&scratch)?)?;
    admit_roots(root, plan)?;
    // Admission synchronizes both inventories immediately before policy publication.
    canonical_grants(&mut request)?;
    let (pid, started) = super::drive::identity()?;
    let payload = PolicyFile {
        pid,
        started,
        data: crate::secure_fs::canonicalize(data)?,
        project: crate::secure_fs::canonicalize(root)?,
        scratch,
        git_settings: tools::git_settings(env, &plan.tools)?,
        request,
    };
    super::launch::files(&payload, 'Z')?;
    let _phase = super::timing::Phase::start("policy_write");
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .share_mode(0)
        .open(&path)?;
    // This transient file is consumed on this boot, not recovered after power loss.
    let saved = serde_json::to_vec(&payload)
        .map_err(std::io::Error::other)
        .and_then(|bytes| file.write_all(&bytes));
    drop(file);
    if let Err(error) = saved {
        let _ = fs::remove_file(&path);
        return Err(error.into());
    }
    scratch_guard.0 = None;
    Ok((path, lease))
}

/// Admits the writable roots; an observation writes nothing, so it needs no admission or sweep.
fn admit_roots(root: &Path, plan: &Plan) -> Result<(), Error> {
    if plan.read_only {
        return Ok(());
    }
    let link_roots: Vec<_> = plan
        .scratch()?
        .iter()
        .skip(1)
        .map(|p| PathBuf::from(p.as_str()))
        .collect();
    super::ledger::admit(root, &link_roots, &plan.credentials, &plan.secrets)?;
    for extra in &plan.extra {
        super::ledger::admit(
            Path::new(extra.as_str()),
            &link_roots,
            &plan.credentials,
            &plan.secrets,
        )?;
    }
    Ok(())
}

struct ScratchGuard(Option<PathBuf>);
impl Drop for ScratchGuard {
    fn drop(&mut self) {
        if let Some(path) = &self.0
            && let Err(error) = fs::remove_dir_all(path)
        {
            eprintln!("sandbox scratch cleanup failed: {error}");
        }
    }
}

pub(in crate::command_sandbox) use super::recovery::cleanup_invocation;
