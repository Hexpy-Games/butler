//! Model-facing feedback for contained-read failures, never a user notice.

/// Adds cautious feedback to failed contained reads.
/// Stderr alone cannot distinguish a sandbox denial from DAC, another LSM, or application output.
/// Call only for failed commands actually run with read-only access.
pub fn sandbox_denial(stderr: &str) -> Option<&'static str> {
    #[cfg(target_os = "linux")]
    {
        let text = stderr.to_ascii_lowercase();
        [
            "permission denied",
            "operation not permitted",
            "read-only file system",
            "device or resource busy",
        ]
        .iter()
        .any(|signature| text.contains(signature))
        .then_some("possible")
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = stderr;
        None
    }
}

/// Fixed feedback for a contained command that exited non-zero: what it
/// could reach and how to rerun. It never guesses an OS cause.
pub fn contained_failure(write: &[&std::path::Path], read: &[&std::path::Path]) -> String {
    let list = |paths: &[&std::path::Path]| {
        paths
            .iter()
            .map(|path| path.display().to_string())
            .collect::<Vec<_>>()
            .join(", ")
    };
    let scoped = super::contained_reads_scoped();
    let open = list(read);
    let reads = match (scoped, open.is_empty()) {
        (true, true) => "only the project and installed tools".to_owned(),
        (true, false) => format!("only the project, {open} and installed tools"),
        (false, true) => {
            "the project and the rest of the computer except secrets and Butler data".to_owned()
        }
        (false, false) => format!(
            "the project, {open}, and the rest of the computer except secrets and Butler data"
        ),
    };
    // A read stays read-only: writing needs a mutation rerun.
    let mutation = if write.is_empty() {
        "If it had to write, rerun with state_effect \"mutation\". "
    } else {
        ""
    };
    let rerun = if cfg!(target_os = "linux") && !super::mount_tier_available() {
        format!(
            "This host runs a limited sandbox: deleting or renaming top-level project entries, setting setuid or setgid bits, and changing file owners or extended attributes are blocked. {mutation}If it needs those operations or must write outside the project, rerun with `sandbox:\"none\"`; the user is asked."
        )
    } else if super::folder_write_available() {
        let scoped_reads = if scoped {
            " or reads outside the project"
        } else {
            ""
        };
        format!(
            "{mutation}If it had to write outside the project, rerun with `folders: [{{path, access: \"write\"}}]`; the user is asked once. Declare `folders` only for writes outside the project{scoped_reads}; plain reads need no declaration."
        )
    } else {
        format!(
            "{mutation}To write outside the project, rerun with `sandbox:\"none\"`; the user is asked."
        )
    };
    let (socket_scope, socket) = if super::socket_folders_grantable() {
        (
            " outside the project and allowed write folders",
            " If the command must connect to a Unix socket (an SSH agent, a database), rerun it with state_effect \"mutation\" and that socket's folder in `folders` (access \"write\"); the user is asked once.",
        )
    } else if cfg!(target_os = "linux") {
        (
            "",
            " Commands that connect to a Unix socket (an SSH agent, a database) need `sandbox:\"none\"`; the user is asked once.",
        )
    } else {
        ("", "")
    };
    format!(
        "This command ran contained. It could write only in: {}. It could read {reads}. Network was open; local service sockets are closed{socket_scope}. {rerun}{socket} Check what the command already changed before rerunning.",
        if write.is_empty() {
            "nothing".to_owned()
        } else {
            list(write)
        }
    )
}

/// Prefix emitted by the sandbox helper when policy setup fails.
pub const ISOLATION_FAILURE_MARKER: &str = "command_observation_isolation_unavailable:";

/// Returns the reason from a trampoline setup failure, including an empty reason.
pub fn isolation_failure(exit_code: Option<i32>, stderr: &[u8]) -> Option<String> {
    if !isolation_failure_exit(exit_code) {
        return None;
    }
    let reason = stderr.strip_prefix(ISOLATION_FAILURE_MARKER.as_bytes())?;
    Some(String::from_utf8_lossy(reason).trim().to_owned())
}

/// Whether this host can report a trampoline setup failure at this exit code.
pub fn isolation_failure_exit(exit_code: Option<i32>) -> bool {
    cfg!(any(target_os = "linux", windows)) && exit_code == Some(125)
}

/// Reserved helper timeout status, qualified by its trailing stderr marker.
pub const EXECUTION_TIMEOUT_EXIT: i32 = 124;
/// Emitted only when MXC reports a timed out container after draining output.
pub const EXECUTION_TIMEOUT_MARKER: &str = "butler_command_execution_timed_out";
/// Whether an exit needs timeout-marker inspection.
pub fn execution_timeout_exit(exit_code: Option<i32>) -> bool {
    cfg!(windows) && exit_code == Some(EXECUTION_TIMEOUT_EXIT)
}
/// Distinguishes an MXC timeout from a command which itself exits 124.
pub fn execution_timeout(exit_code: Option<i32>, stderr_tail: &[u8]) -> bool {
    execution_timeout_exit(exit_code)
        && stderr_tail
            .trim_ascii_end()
            .ends_with(EXECUTION_TIMEOUT_MARKER.as_bytes())
}

/// Helper execution/capture failure, distinct from a policy setup refusal.
pub const EXECUTION_FAILURE_EXIT: i32 = 126;
/// Trailer emitted after reporting a failed wait or incomplete output relay.
pub const EXECUTION_FAILURE_MARKER: &str = "butler_command_execution_failed";
/// Recognizes an explicit Windows helper execution failure.
pub fn execution_failure(exit_code: Option<i32>, tail: &[u8]) -> bool {
    cfg!(windows)
        && exit_code == Some(EXECUTION_FAILURE_EXIT)
        && tail
            .trim_ascii_end()
            .ends_with(EXECUTION_FAILURE_MARKER.as_bytes())
}

/// Whether this host can emit the execution failure protocol.
pub fn execution_failure_exit(exit_code: Option<i32>) -> bool {
    cfg!(windows) && exit_code == Some(EXECUTION_FAILURE_EXIT)
}
