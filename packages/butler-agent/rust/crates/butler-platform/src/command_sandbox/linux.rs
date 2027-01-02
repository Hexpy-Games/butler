//! Safe Landlock trampoline; never restrict the multithreaded agent itself.
pub(super) mod complement;
mod data_reads;
mod generated;
mod links;
mod mountns;
mod process;
mod rediscovery;
mod seccomp;
mod timing;
pub(super) mod unresolved;
#[cfg(feature = "test-support")]
pub use mountns::verify_mount_plan_contract;

use std::collections::{BTreeSet, HashMap};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use landlock::{
    ABI, Access, AccessFs, AccessNet, CompatLevel, Compatible, Ruleset, RulesetAttr,
    RulesetCreated, RulesetStatus, Scope,
};
use serde::{Deserialize, Serialize};

use super::host_capabilities::unavailable;
use super::project_secrets::discover_project_secrets;
use super::{Invocation, Level, ProtectError, Protection, SandboxCapabilities, SandboxError};
use data_reads::helper_invocation;

type Error = Box<dyn std::error::Error>;

#[derive(Serialize, Deserialize)]
struct Policy {
    denied: Vec<PathBuf>,
    credentials: Vec<PathBuf>,
    allowed: Vec<PathBuf>,
    tcp: bool,
    project: Option<PathBuf>,
    /// Canonical folder roots. May include the primary in a one-root folder sandbox.
    #[serde(default)]
    extra: Vec<PathBuf>,
    writable: Vec<PathBuf>,
    write_denied: Vec<PathBuf>,
    /// The host probe found a mount tier. Only project policies are masked.
    #[serde(default)]
    mountns: bool,
    #[serde(default)]
    mountns_plus: bool,
    #[serde(skip)]
    secrets: Vec<PathBuf>,
    #[serde(skip)]
    mask_scopes: Vec<PathBuf>,
    /// Other mount views of the writable roots, withheld as a whole.
    #[serde(skip)]
    views: Vec<PathBuf>,
    /// Device of each mount target, read before any mask is mounted.
    #[serde(skip)]
    mounts: HashMap<PathBuf, u64>,
}

fn helper() -> std::io::Result<PathBuf> {
    static HELPER: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    HELPER
        .get_or_init(|| locate_helper().ok())
        .clone()
        .ok_or_else(|| std::io::Error::other("no sandbox helper path"))
}

fn locate_helper() -> std::io::Result<PathBuf> {
    #[cfg(feature = "test-support")]
    if let Some(path) = std::env::var_os("NEXTEST_BIN_EXE_butler-sandbox")
        .or_else(|| std::env::var_os("NEXTEST_BIN_EXE_butler_sandbox"))
    {
        return Ok(PathBuf::from(path));
    }
    let executable = std::env::current_exe()?;
    let parent = executable
        .parent()
        .ok_or_else(|| std::io::Error::other("no executable parent"))?;
    #[cfg(feature = "test-support")]
    let parent = if parent.file_name().is_some_and(|name| name == "deps") {
        parent
            .parent()
            .ok_or_else(|| std::io::Error::other("no profile directory"))?
    } else {
        parent
    };
    Ok(parent.join("butler-sandbox"))
}

pub(super) fn probe() -> SandboxCapabilities {
    if !abi_available(3)
        || Ruleset::default()
            .set_compatibility(CompatLevel::HardRequirement)
            .handle_access(AccessFs::from_all(ABI::V3))
            .and_then(Ruleset::create)
            .is_err()
    {
        return unavailable("Landlock ABI v3 is required");
    }
    let Ok(helper) = helper() else {
        return unavailable("butler-sandbox helper is missing");
    };
    if !helper.is_file() {
        return unavailable("butler-sandbox helper is missing");
    }
    let tcp = tcp_available();
    let seccomp = Command::new(helper)
        .arg("--probe-seccomp")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success());
    SandboxCapabilities {
        read_only: if !seccomp {
            Level::Partial("metadata seccomp unavailable")
        } else if !ioctl_available() {
            Level::Partial("Landlock device ioctl restriction requires ABI v5")
        } else if !scopes_available() {
            Level::Partial("Landlock signal and abstract socket scoping requires ABI v6")
        } else {
            Level::Enforced
        },
        process_scoping: if scopes_available() {
            Level::Enforced
        } else {
            Level::Unavailable("Landlock signal and abstract socket scoping requires ABI v6")
        },
        network_deny: if seccomp {
            Level::Enforced
        } else if tcp {
            Level::Partial("TCP only")
        } else {
            Level::Unavailable("seccomp and Landlock TCP unavailable")
        },
        private_reads: Level::Partial(
            "private root contents denied; project regular secrets at top level; directory names and secret symlinks need lexical guard",
        ),
        write_protection: Level::Unavailable("Linux protected roots are deferred"),
        project_write: if seccomp && scopes_available() && ioctl_available() {
            if mountns::available() {
                Level::Enforced
            } else {
                Level::Partial(mountns::reason())
            }
        } else {
            Level::Unavailable("project writes require Landlock ABI v6 and network denial")
        },
    }
}

fn abi_available(required: u32) -> bool {
    #[cfg(feature = "test-support")]
    if std::env::var("BUTLER_TEST_LANDLOCK_ABI")
        .ok()
        .and_then(|value| value.parse::<u32>().ok())
        .is_some_and(|abi| abi < required)
    {
        return false;
    }
    let _ = required;
    true
}

fn tcp_available() -> bool {
    static TCP: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *TCP.get_or_init(|| {
        Ruleset::default()
            .set_compatibility(CompatLevel::HardRequirement)
            .handle_access(AccessNet::from_all(ABI::V4))
            .and_then(Ruleset::create)
            .is_ok()
    })
}

// Probe individual optional rights with hard requirements; never silently
// drop a boundary and report it as enforced. No probe restricts this thread.
fn ioctl_available() -> bool {
    static IOCTL: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *IOCTL.get_or_init(|| {
        abi_available(5)
            && Ruleset::default()
                .set_compatibility(CompatLevel::HardRequirement)
                .handle_access(AccessFs::IoctlDev)
                .and_then(Ruleset::create)
                .is_ok()
    })
}

fn scopes_available() -> bool {
    static SCOPES: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *SCOPES.get_or_init(|| {
        abi_available(6)
            && Ruleset::default()
                .set_compatibility(CompatLevel::HardRequirement)
                .handle_access(AccessFs::from_all(ABI::V3))
                .and_then(|rules| rules.scope(Scope::Signal | Scope::AbstractUnixSocket))
                .and_then(Ruleset::create)
                .is_ok()
    })
}

fn ruleset(tcp: bool) -> Result<RulesetCreated, Error> {
    // Admission requires all these rights. The child repeats the hard
    // requirement, never re-probes or silently degrades an admitted policy.
    let mut rules = Ruleset::default()
        .set_compatibility(CompatLevel::HardRequirement)
        .handle_access(AccessFs::from_all(ABI::V5))?
        .scope(Scope::Signal | Scope::AbstractUnixSocket)?;
    if tcp {
        rules = rules.handle_access(AccessNet::from_all(ABI::V4))?;
    }
    Ok(rules.create()?)
}

pub(super) fn read_only_contained(
    invocation: Invocation,
    environment: &HashMap<String, String>,
    denied: &[&Path],
    allowed: &[&Path],
) -> Result<Invocation, SandboxError> {
    if !super::capabilities().read_only.is_enforced() {
        return Err(SandboxError::ReadOnlyUnavailable);
    }
    let policy = Policy {
        denied: denied.iter().map(|path| path.to_path_buf()).collect(),
        credentials: super::credentials::secret_roots(environment),
        allowed: allowed.iter().map(|path| path.to_path_buf()).collect(),
        tcp: false,
        project: None,
        extra: Vec::new(),
        writable: Vec::new(),
        write_denied: Vec::new(),
        mountns: mountns::available(),
        mountns_plus: false,
        secrets: Vec::new(),
        mask_scopes: Vec::new(),
        views: Vec::new(),
        mounts: HashMap::new(),
    };
    helper_invocation(
        policy,
        environment,
        invocation,
        SandboxError::ReadOnlyUnavailable,
    )
}

pub(super) fn protect_writes(
    invocation: Invocation,
    _root: &Path,
) -> Result<Protection, ProtectError> {
    Ok(Protection::Unavailable(invocation))
}

pub(super) fn project_write(
    invocation: Invocation,
    environment: &HashMap<String, String>,
    root: &Path,
    extra_roots: &[&Path],
    writable: &[&Path],
    denied: &[&Path],
    _toolchain_roots: Option<&crate::command_sandbox::ToolchainRoots>,
) -> Result<Invocation, SandboxError> {
    if !super::project_write_available()
        || (!extra_roots.is_empty() && !super::folder_write_available())
    {
        return Err(SandboxError::ProjectWriteUnavailable);
    }
    let real = crate::secure_fs::canonicalize(root)?;
    let extra = extra_roots
        .iter()
        .map(crate::secure_fs::canonicalize)
        .collect::<Result<Vec<_>, _>>()?;
    // The helper inventories project secrets immediately before containment.
    // Do not repeat a potentially huge inventory in the exec argument block.
    let mut walks = vec![rediscovery::Rediscovery::new(root, &real)?];
    for (root, path) in extra_roots.iter().zip(&extra) {
        if path != &real {
            walks.push(rediscovery::Rediscovery::new(root, path)?);
        }
    }
    let denied: Vec<_> = denied
        .iter()
        .copied()
        .filter(|path| !walks.iter_mut().any(|walk| walk.reaches(path)))
        .collect();
    let mut allowed = vec![real.clone()];
    allowed.extend(extra.iter().filter(|path| *path != &real).cloned());
    let policy = Policy {
        // Outside reads match ReadOnly. Denials of existing project secrets
        // retain both their lexical path and resolved aliases in complement.
        denied: denied
            .iter()
            .filter(|path| {
                path.starts_with(root)
                    || path.starts_with(&real)
                    || extra_roots.iter().any(|root| path.starts_with(root))
                    || extra.iter().any(|root| path.starts_with(root))
            })
            .map(|path| path.to_path_buf())
            .collect(),
        write_denied: denied.iter().map(|path| path.to_path_buf()).collect(),
        credentials: super::credentials::roots(environment),
        allowed,
        tcp: false,
        project: Some(real),
        extra,
        mountns: mountns::available(),
        mountns_plus: mountns::tier() == mountns::Tier::MPlus,
        secrets: Vec::new(),
        mask_scopes: Vec::new(),
        views: Vec::new(),
        mounts: HashMap::new(),
        writable: writable
            .iter()
            .map(crate::secure_fs::canonicalize)
            .collect::<Result<_, _>>()?,
    };
    helper_invocation(
        policy,
        environment,
        invocation,
        SandboxError::ProjectWriteUnavailable,
    )
}

pub(super) fn trampoline() -> Result<(), Error> {
    let mut timing = timing::Timing::new();
    let mut arguments = std::env::args().skip(1);
    match arguments.next().as_deref() {
        Some("--probe-seccomp") => return seccomp::apply(seccomp::Metadata::Denied),
        Some("--probe-mountns-child") => return mountns::probe_child(),
        Some("--probe-mountns") => {
            match mountns::tier() {
                mountns::Tier::MPlus => println!("M+"),
                mountns::Tier::M => println!("M"),
                mountns::Tier::L => println!("L {}", mountns::reason()),
            }
            return Ok(());
        }
        Some("--policy") => {}
        _ => return Err("expected --policy".into()),
    }
    let mut policy: Policy = serde_json::from_str(&arguments.next().ok_or("missing policy")?)?;
    let files = data_reads::attachment_arguments(&mut arguments)?;
    let program = arguments.next().ok_or("missing program")?;
    timing.mark("policy_parse");
    let refuse_locked = !policy.mountns;
    if let Some(root) = &policy.project {
        // The parent sends only denials the walk cannot rediscover; resolve
        // those fully, and discovered entries only where they are symlinks.
        let mut secrets = Vec::new();
        for root in std::iter::once(root).chain(policy.extra.iter().filter(|path| *path != root)) {
            let entries = discover_project_secrets(root)?;
            secrets.extend(complement::entry_aliases(entries, refuse_locked)?);
        }
        timing.mark("project_secrets");
        policy.denied = complement::aliases(&policy.denied, refuse_locked)?;
        policy.write_denied = complement::aliases(&policy.write_denied, refuse_locked)?;
        policy.credentials = complement::aliases(&policy.credentials, refuse_locked)?;
        policy.denied.extend(secrets.iter().cloned());
        policy.write_denied.extend(secrets.iter().cloned());
        policy.secrets = secrets;
    } else {
        for root in &policy.allowed {
            policy.denied.extend(complement::project_secrets(root)?);
        }
        timing.mark("project_secrets");
        policy.denied = complement::aliases(&policy.denied, refuse_locked)?;
        policy.credentials = complement::aliases(&policy.credentials, refuse_locked)?;
    }
    timing.mark("credential_aliases");
    mountns::expand_views(&mut policy)?;
    timing.mark("expand_views");
    let tier = install_policy(&policy, &files, &mut timing)?;
    timing.report(tier);
    // Dropped already by tool_environment; also remove it for direct invocations.
    let mut command = Command::new(program);
    if let Some(root) = &policy.project {
        let parents = std::iter::once(root)
            .chain(&policy.extra)
            .map(|root| root.parent().ok_or("project has no parent"))
            .collect::<Result<BTreeSet<_>, _>>()?;
        command.env("GIT_CEILING_DIRECTORIES", std::env::join_paths(parents)?);
    }
    let error = command.args(arguments).env_remove("WSL_INTEROP").exec();
    Err(error.into())
}

pub(super) fn prepare_project_write(
    root: &Path,
    data: &Path,
) -> std::io::Result<super::ProjectWritePreparation> {
    generated::prepare(root, data)
}

fn install_policy(
    policy: &Policy,
    files: &[PathBuf],
    timing: &mut timing::Timing,
) -> Result<mountns::Tier, Error> {
    let cwd = std::env::current_dir()?;
    if policy.project.is_some() {
        links::validate(policy)?;
    }
    let masked = if policy.mountns && policy.project.is_some() {
        mountns::mask(policy).ok()
    } else {
        None
    };
    if !policy.extra.is_empty() && masked.is_none() {
        return Err("allowed folders need the mount tier".into());
    }
    let mounted = masked.is_some();
    // M+ only adds read-only mounts; a failure keeps M's metadata denial.
    let sealed = masked
        .as_ref()
        .and_then(|masking| masking.sealing.as_ref())
        .is_some_and(|sealing| sealing.seal(&policy.views).is_ok());
    if policy.mountns && policy.project.is_some() {
        // The old cwd may name the unmasked mount below new ones, even after
        // a partial mask that fell back to Tier L.
        nix::unistd::chdir(&cwd)?;
    }
    let mut rules = ruleset(policy.tcp)?;
    timing.mark("ruleset_and_mounts");
    let hidden: Vec<_> = if mounted {
        policy
            .secrets
            .iter()
            .chain(&policy.views)
            .cloned()
            .collect()
    } else {
        Vec::new()
    };
    complement::apply(
        &mut rules,
        &policy.denied,
        &policy.allowed,
        &policy.credentials,
        &hidden,
        &policy.mounts,
        timing,
    )?;
    data_reads::grant_attachments(&mut rules, files)?;
    let withheld = masked.as_ref().map(|masking| masking.withheld.as_slice());
    if policy.project.is_some() {
        complement::project_write(&mut rules, policy, withheld, &policy.mounts)?;
    }
    timing.mark("project_write");
    let status = rules.restrict_self()?;
    timing.mark("restrict_self");
    if status.ruleset != RulesetStatus::FullyEnforced || !status.no_new_privs {
        return Err("Landlock was not fully enforced".into());
    }
    // Open metadata calls only when every mount outside the writable roots
    // is read-only and every protected path is masked. A command can cause
    // masking to fail, so that fallback keeps metadata calls denied.
    let metadata = if sealed && withheld.is_some_and(<[PathBuf]>::is_empty) {
        seccomp::Metadata::Open
    } else if policy.project.is_some() && !policy.mountns {
        seccomp::Metadata::Modes
    } else {
        seccomp::Metadata::Denied
    };
    seccomp::apply(metadata)?;
    timing.mark("seccomp");
    Ok(match (mounted, sealed) {
        (true, true) => mountns::Tier::MPlus,
        (true, false) => mountns::Tier::M,
        _ => mountns::Tier::L,
    })
}

#[cfg(feature = "test-support")]
pub(super) fn project_mount_aliases(root: &Path) -> std::io::Result<Vec<PathBuf>> {
    mountns::project_aliases(root).map_err(|error| std::io::Error::other(error.to_string()))
}

pub(super) fn cleanup_generated(root: &Path, data: &Path) -> std::io::Result<()> {
    generated::finish(root, data, None)
}

pub(super) use generated::RunShare;

pub(super) fn remember_probe(data: &Path) {
    mountns::remember(data);
}

pub(super) fn mount_tier_available() -> bool {
    mountns::available()
}

pub(super) fn metadata_tier_available() -> bool {
    mountns::tier() == mountns::Tier::MPlus
}
