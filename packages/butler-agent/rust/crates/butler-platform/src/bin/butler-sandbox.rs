//! Single-threaded command boundary: exec retains the PID and process group.
#![forbid(unsafe_code)]

#[cfg(any(target_os = "linux", windows))]
use butler_platform::command_sandbox::ISOLATION_FAILURE_MARKER;

#[cfg(target_os = "linux")]
fn main() {
    if let Err(error) = butler_platform::command_sandbox::trampoline() {
        eprintln!("{ISOLATION_FAILURE_MARKER} {error}");
        std::process::exit(125);
    }
}

#[cfg(windows)]
fn main() {
    match butler_platform::command_sandbox::windows_sandbox_helper() {
        Ok(code) => std::process::exit(code),
        Err(error) => {
            eprintln!("{ISOLATION_FAILURE_MARKER} {error}");
            std::process::exit(125);
        }
    }
}
#[cfg(not(any(target_os = "linux", windows)))]
fn main() {}
