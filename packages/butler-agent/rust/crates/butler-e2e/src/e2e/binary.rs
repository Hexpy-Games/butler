//! Locates (and by default builds) the `butler-agent` executable under test.
//!
//! `BUTLER_E2E_BIN` selects a prebuilt binary. Otherwise the harness runs
//! `cargo build -p butler-agent --bin butler-agent --features e2e-fixtures`
//! once per test process, so
//! `cargo test -p butler-e2e` (and `cargo mutants` using it) always exercises
//! the binary built from the current sources. `BUTLER_E2E_SKIP_BUILD=1` uses
//! the existing workspace binary without rebuilding.
//! Any located binary must answer `--e2e-fixtures` (a fixture build) unless
//! `BUTLER_E2E_WITHOUT_FIXTURES=1` declares a shipped one.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;

use super::config::{flag, nonempty};
use super::{HarnessError, harness_error};

static BINARY: OnceLock<Result<PathBuf, String>> = OnceLock::new();
static LOCATED_BINARY: OnceLock<Result<PathBuf, String>> = OnceLock::new();

/// Cargo/nextest supplies the manifest directory remapped to the runtime workspace.
pub fn manifest_dir() -> PathBuf {
    if let Some(root) =
        nonempty("BUTLER_E2E_WORKSPACE_ROOT").or_else(|| nonempty("NEXTEST_WORKSPACE_ROOT"))
    {
        return PathBuf::from(root).join("crates/butler-e2e");
    }
    std::env::var_os("CARGO_MANIFEST_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")))
}

pub fn crate_root() -> PathBuf {
    manifest_dir()
}

pub fn workspace_root() -> PathBuf {
    manifest_dir().join("../..")
}

/// `packages/butler-agent/resources` as shipped next to the binary.
pub fn resource_source() -> PathBuf {
    nonempty("BUTLER_E2E_RESOURCES")
        .map(PathBuf::from)
        .unwrap_or_else(|| workspace_root().join("../resources"))
}

pub fn agent_binary() -> Result<PathBuf, HarnessError> {
    let binary = located_binary()?;
    BINARY
        .get_or_init(|| {
            if !flag("BUTLER_E2E_WITHOUT_FIXTURES") {
                require_fixtures(&binary)?;
            }
            Ok(binary)
        })
        .clone()
        .map_err(harness_error)
}

pub(super) fn located_binary() -> Result<PathBuf, HarnessError> {
    if !super::config::tier_selected() {
        return Err(harness_error("agent binary requires the E2E tier gate"));
    }
    LOCATED_BINARY
        .get_or_init(locate)
        .clone()
        .map_err(harness_error)
}

/// Remove crate metadata inherited from the outer Cargo invocation.
pub fn scrub_cargo_env(cmd: &mut Command) {
    for (name, _) in std::env::vars_os() {
        let key = name.as_encoded_bytes();
        if key.starts_with(b"CARGO_PKG_")
            || key.starts_with(b"CARGO_MANIFEST_")
            || key.starts_with(b"CARGO_BIN_")
            || matches!(
                key,
                b"CARGO_CRATE_NAME"
                    | b"CARGO_PRIMARY_PACKAGE"
                    | b"CARGO_TARGET_TMPDIR"
                    | b"CARGO_RUSTC_CURRENT_DIR"
            )
        {
            cmd.env_remove(name);
        }
    }
}

fn locate() -> Result<PathBuf, String> {
    if let Some(path) = nonempty("BUTLER_E2E_BIN") {
        let path = PathBuf::from(path);
        return if path.is_file() {
            Ok(path)
        } else {
            Err(format!("BUTLER_E2E_BIN does not exist: {}", path.display()))
        };
    }
    let profile = if cfg!(debug_assertions) {
        "debug"
    } else {
        "release"
    };
    let target = nonempty("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| workspace_root().join("target"));
    let binary = target
        .join(profile)
        .join(format!("butler-agent{}", std::env::consts::EXE_SUFFIX));
    if !flag("BUTLER_E2E_SKIP_BUILD") {
        let cargo = nonempty("CARGO").unwrap_or_else(|| "cargo".into());
        let mut command = Command::new(cargo);
        command.current_dir(workspace_root()).args([
            "build",
            "--quiet",
            "-p",
            "butler-agent",
            "--bin",
            "butler-agent",
            "-p",
            "butler-platform",
            "--bin",
            "butler-sandbox",
            "--features",
            "butler-platform/test-support,butler-agent/e2e-fixtures",
        ]);
        if profile == "release" {
            command.arg("--release");
        }
        scrub_cargo_env(&mut command);
        let status = command
            .status()
            .map_err(|error| format!("cannot run cargo build for butler-agent: {error}"))?;
        if !status.success() {
            return Err(format!("cargo build -p butler-agent failed: {status}"));
        }
    }
    if binary.is_file() {
        Ok(binary)
    } else {
        Err(format!(
            "butler-agent binary missing at {}; build it or set BUTLER_E2E_BIN",
            binary.display()
        ))
    }
}

/// Check that the binary honours the App clock and other fixture hooks.
pub(super) fn require_fixtures(binary: &Path) -> Result<(), String> {
    let probe = Command::new(binary)
        .arg("--e2e-fixtures")
        .env_clear()
        .envs(system_environment())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|error| format!("cannot run {}: {error}", binary.display()))?;
    if probe.success() {
        return Ok(());
    }
    Err(format!(
        "{} lacks butler-agent/e2e-fixtures, so BUTLER_E2E_APP_NOW and the other \
         fixture hooks are inert. Build it with --features \
         butler-platform/test-support,butler-agent/e2e-fixtures, or set \
         BUTLER_E2E_WITHOUT_FIXTURES=1 for a shipped binary and skip \
         ::requires_e2e_fixtures::",
        binary.display()
    ))
}

/// Nextest remaps non-test executables when consuming an archive. Prefer its
/// runtime path; cargo test puts this fixture next to the deps directory.
pub fn mcp_fixture_binary() -> Result<PathBuf, HarnessError> {
    fixture_binary("e2e-mcp-fixture")
}

/// A `butler-e2e` companion binary. Compile-time `CARGO_BIN_EXE_*` paths name
/// the build machine, so archived nextest runs elsewhere use its runtime
/// `NEXTEST_BIN_EXE_*` path; cargo test puts the binary next to `deps`.
pub fn fixture_binary(name: &str) -> Result<PathBuf, HarnessError> {
    if let Some(path) = nonempty(&format!("NEXTEST_BIN_EXE_{name}"))
        .or_else(|| nonempty(&format!("NEXTEST_BIN_EXE_{}", name.replace('-', "_"))))
    {
        return Ok(PathBuf::from(path));
    }
    let executable = std::env::current_exe()?;
    let profile = executable
        .parent()
        .and_then(Path::parent)
        .ok_or_else(|| harness_error("test executable has no profile directory"))?;
    let path = profile.join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
    if !path.is_file() {
        return Err(harness_error(format!(
            "fixture binary missing: {}",
            path.display()
        )));
    }
    Ok(path)
}

/// What a program started with a cleared environment still needs to start:
/// nothing on Unix; on Windows the system folders (Winsock fails without
/// `SystemRoot`). Pass to `Command::envs` after `env_clear`.
pub fn system_environment() -> Vec<(&'static str, std::ffi::OsString)> {
    // LLVM_PROFILE_FILE is set only by the coverage measurement (e2e-coverage.py).
    butler_platform::process_control::SYSTEM_ENVIRONMENT
        .iter()
        .chain(&["LLVM_PROFILE_FILE"])
        .filter_map(|name| std::env::var_os(name).map(|value| (*name, value)))
        .collect()
}
