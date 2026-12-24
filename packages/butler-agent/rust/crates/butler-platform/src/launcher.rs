//! Runnable programs: marking a file executable, recognizing one, where this
//! host keeps system-wide programs, and the user's `butler` command launcher.
//!
//! Unix runs any file with an execute bit; Windows runs files by their
//! extension and has no execute bit to set.
//!

use std::ffi::OsStr;
use std::fs::Metadata;
use std::io;
use std::path::{Path, PathBuf};

#[cfg(unix)]
mod unix;
#[cfg(unix)]
use unix as sys;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as sys;

/// Makes the file at `path` runnable by name: writable by its owner and
/// executable by everyone (0755). `None` on hosts that run files by their
/// extension (Windows).
pub fn mark_executable(path: &Path) -> Option<io::Result<()>> {
    sys::mark_executable(path)
}

/// Whether the file `metadata` describes (named `path`) can be run by name: a
/// file with an execute bit on Unix; a `.exe`, `.com`, `.bat` or `.cmd` file
/// on Windows.
pub fn is_executable(path: &Path, metadata: &Metadata) -> bool {
    sys::is_executable(path, metadata)
}

/// Resolves `program` to an existing file path without spawning a process.
///
/// If `program` contains a path separator, returns it when it is a file.
/// Otherwise searches `PATH` (trying `PATHEXT` extensions on Windows).
pub fn find_executable(program: &str) -> Option<PathBuf> {
    find_executable_in(program, std::env::var_os("PATH").as_deref())
}

/// [`find_executable`] over `path` (a PATH value; `None` = no PATH) instead
/// of this process's PATH. A `program` containing a path separator is
/// returned when it is a file, whatever `path` is.
pub fn find_executable_in(program: &str, path: Option<&OsStr>) -> Option<PathBuf> {
    if program.is_empty() {
        return None;
    }
    if program.contains(std::path::is_separator) {
        let candidate = PathBuf::from(program);
        return candidate.is_file().then_some(candidate);
    }
    std::env::split_paths(path?).find_map(|dir| sys::find_in_dir(&dir, program))
}

/// Where this host installs system-wide programs, most specific first
/// (package managers before the system): `/opt/homebrew/bin`,
/// `/usr/local/bin` and `/usr/bin` on Unix; none on Windows, where programs
/// are found through `PATH`.
pub fn system_program_dirs() -> Vec<PathBuf> {
    sys::system_program_dirs()
}

/// Whether owner, group and others may all run the file `metadata`
/// describes: every execute bit set on Unix; any file on Windows, which has
/// no execute bits.
pub fn is_runnable_by_all(metadata: &Metadata) -> bool {
    sys::is_runnable_by_all(metadata)
}

/// The installed Agent executable's file name on this host.
pub const AGENT_BINARY: &str = sys::AGENT_BINARY;

/// The command launcher in a standalone release payload.
pub const STANDALONE_LAUNCHER: &str = sys::STANDALONE_LAUNCHER;

/// Whether the payload launcher has the platform's exact executable binding.
pub fn standalone_launcher_is_expected(root: &Path) -> bool {
    sys::standalone_launcher_is_expected(root)
}

/// This host as Node's `process.platform` names it: `darwin`, `linux`,
/// `win32` (other hosts keep Rust's name).
pub fn node_platform() -> &'static str {
    match std::env::consts::OS {
        "macos" => "darwin",
        "windows" => "win32",
        other => other,
    }
}

/// This host's architecture as Node's `process.arch` names it: `arm64`, `x64`
/// (other architectures keep Rust's name).
pub fn node_architecture() -> &'static str {
    match std::env::consts::ARCH {
        "aarch64" => "arm64",
        "x86_64" => "x64",
        other => other,
    }
}

/// The current host and command shell for the Agent's system prompt.
pub fn runtime_prompt_environment() -> String {
    let (os, shell) = match std::env::consts::OS {
        "macos" => ("macOS", "POSIX shell (/bin/sh)"),
        "windows" => ("Windows", "PowerShell"),
        "linux" => ("Linux", "POSIX shell (/bin/sh)"),
        other => (other, "system shell"),
    };
    format!("OS: {os}\nShell: {shell}")
}

/// The `<os>-<arch>` tag of the release artifacts that run on this host:
/// `darwin-arm64`, `linux-x64`, `windows-x64`, ... (other architectures keep
/// Rust's name).
pub fn release_platform() -> String {
    format!("{}-{}", sys::RELEASE_OS, node_architecture())
}

/// The release artifact for a registered computer's OS and architecture.
pub fn release_platform_for(os: &str, arch: &str) -> Option<&'static str> {
    match (os, arch) {
        ("macos", "arm64") => Some("darwin-arm64"),
        ("linux", "x64") => Some("linux-x64"),
        ("linux", "arm64") => Some("linux-arm64"),
        ("windows", "x64") => Some("windows-x64"),
        _ => None,
    }
}

/// Resolves the installed command alias to its verified original executable.
pub(crate) fn canonical_command_executable(path: PathBuf) -> io::Result<PathBuf> {
    sys::canonical_command_executable(path)
}
