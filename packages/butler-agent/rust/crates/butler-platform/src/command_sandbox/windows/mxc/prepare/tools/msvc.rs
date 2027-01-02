//! Read-only compiler discovery; no installation or registry mutation.
use super::{Discovery, Error, environment, physical};
use crate::command_sandbox::mxc_policy::toolchain::Msvc;
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    process::Command,
};

/// Visual Studio component, compiler architecture and Cargo target of the
/// Agent's own architecture.
const NATIVE: (&str, &str, &str) = if cfg!(target_arch = "aarch64") {
    (
        "Microsoft.VisualStudio.Component.VC.Tools.ARM64",
        "arm64",
        "aarch64-pc-windows-msvc",
    )
} else {
    (
        "Microsoft.VisualStudio.Component.VC.Tools.x86.x64",
        "x64",
        "x86_64-pc-windows-msvc",
    )
};

pub(super) fn discover(env: &BTreeMap<String, String>, input: &mut Discovery) -> Result<(), Error> {
    let (component, architecture, triple) = NATIVE;
    let Some(pf) = environment::get(env, "PROGRAMFILES(X86)") else {
        return Ok(());
    };
    let vswhere = Path::new(pf).join("Microsoft Visual Studio/Installer/vswhere.exe");
    if !vswhere.is_file() {
        return Ok(());
    }
    let output = Command::new(vswhere)
        .args([
            "-latest",
            "-products",
            "*",
            "-requires",
            component,
            "-property",
            "installationPath",
        ])
        .output()?;
    if !output.status.success() {
        return Err("vswhere_failed".into());
    }
    let install = String::from_utf8(output.stdout)?;
    let install = install.trim();
    if install.is_empty() {
        return Ok(());
    }
    let version = fs::read_to_string(
        Path::new(install).join("VC/Auxiliary/Build/Microsoft.VCToolsVersion.default.txt"),
    )?;
    let tools = physical(
        &Path::new(install)
            .join("VC/Tools/MSVC")
            .join(version.trim()),
    )?;
    if !input.program_files.iter().any(|p| tools.is_within(p)) {
        return Err("msvc_untrusted_root".into());
    }
    let system = environment::get(env, "SYSTEMROOT").ok_or("SYSTEMROOT required")?;
    let output = Command::new(Path::new(system).join("System32/reg.exe"))
        .args([
            "query",
            "HKLM\\SOFTWARE\\Microsoft\\Windows Kits\\Installed Roots",
            "/v",
            "KitsRoot10",
            "/reg:32",
        ])
        .output()?;
    if !output.status.success() {
        return Ok(());
    }
    let listing = String::from_utf8_lossy(&output.stdout);
    let Some(root) = listing
        .lines()
        .find_map(|line| line.split_once("REG_SZ").map(|(_, value)| value.trim()))
    else {
        return Ok(());
    };
    let root = PathBuf::from(root).join("Lib");
    let Some(latest) = newest_sdk(&root, architecture)? else {
        return Ok(());
    };
    let kits_lib = physical(&latest)?;
    if !input.program_files.iter().any(|p| kits_lib.is_within(p)) {
        return Err("kits_untrusted_root".into());
    }
    input.msvc = Some(Msvc {
        tools,
        kits_lib,
        architecture: architecture.into(),
        triple: triple.into(),
    });
    Ok(())
}

/// The newest SDK with libraries for `architecture`; Lib also holds driver kit folders.
fn newest_sdk(lib: &Path, architecture: &str) -> Result<Option<PathBuf>, Error> {
    Ok(fs::read_dir(lib)?
        .filter_map(Result::ok)
        .filter(|e| {
            e.path()
                .join("um")
                .join(architecture)
                .join("kernel32.lib")
                .is_file()
        })
        .map(|e| e.path())
        .max())
}
