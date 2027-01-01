//! Packaged (MSIX) runs. Windows gives a process with package identity a private per-package
//! copy of its new AppData files and its HKCU writes. A packaged `butler-agent` therefore does
//! its work in a relaunched copy of itself: the copy keeps package identity (Store updates, the
//! startup task). Commands it starts run outside the package, with the user's real AppData
//! and HKCU. Programs shipped in the package, such as `butler-sandbox.exe`, keep its identity.
//! The copy runs in a kill-on-close Job Object that every descendant inherits, so nothing it
//! started outlives the host process (force-kill, Store package update).

use std::sync::OnceLock;

#[cfg(windows)]
#[allow(
    unsafe_code,
    reason = "PROC_THREAD_ATTRIBUTE_DESKTOP_APP_POLICY and JOB_LIST have no safe API (AGENTS.md, Unsafe code)"
)]
mod launch;

/// Set by the host on the relaunched copy: the host's process id.
pub const HOST_PID_VARIABLE: &str = "BUTLER_PACKAGE_HOST_PID";

/// Whether the process has MSIX package identity.
#[cfg(windows)]
pub fn has_package_identity() -> bool {
    windows::ApplicationModel::Package::Current().is_ok()
}

/// Whether the process has MSIX package identity.
#[cfg(not(windows))]
pub fn has_package_identity() -> bool {
    false
}

/// When this process has package identity and is not already the relaunched copy, runs this
/// executable again with the same command line as described above, waits for it, and returns
/// its exit code: the caller exits with it. `Ok(None)`: carry on in this process (not packaged,
/// not Windows, or already the copy).
#[cfg(windows)]
pub fn relaunch_outside_package() -> std::io::Result<Option<u32>> {
    use win32job::{ExtendedLimitInfo, Job};

    if std::env::var_os(HOST_PID_VARIABLE).is_some() || !has_package_identity() {
        return Ok(None);
    }

    let mut limits = ExtendedLimitInfo::new();
    limits.limit_kill_on_job_close();
    limits.limit_breakaway_ok();
    let job = Job::create_with_limit_info(&limits).map_err(std::io::Error::other)?;
    launch::run(&job).map(Some)
}

/// Carries on in the current process on systems without MSIX package identity.
#[cfg(not(windows))]
pub fn relaunch_outside_package() -> std::io::Result<Option<u32>> {
    Ok(None)
}

/// The process id other processes know this Butler process by: the host's id in the relaunched
/// copy, this process's own id everywhere else. Records that a spawner compares with the pid it
/// started (the native-service instance record, the stop intent) use this.
pub fn host_pid() -> u32 {
    static HOST_PID: OnceLock<u32> = OnceLock::new();
    *HOST_PID.get_or_init(|| {
        let own_pid = std::process::id();
        #[cfg(windows)]
        if let Some(pid) = std::env::var(HOST_PID_VARIABLE)
            .ok()
            .and_then(|value| value.parse::<u32>().ok())
        {
            use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};
            let own = Pid::from_u32(own_pid);
            let mut system = System::new();
            system.refresh_processes_specifics(
                ProcessesToUpdate::Some(&[own]),
                true,
                ProcessRefreshKind::nothing(),
            );
            if system.process(own).and_then(sysinfo::Process::parent) == Some(Pid::from_u32(pid)) {
                return pid;
            }
        }
        own_pid
    })
}

/// Whether this process is the host's relaunched copy.
#[cfg(windows)]
pub(crate) fn is_package_copy() -> bool {
    static IS_PACKAGE_COPY: OnceLock<bool> = OnceLock::new();
    *IS_PACKAGE_COPY
        .get_or_init(|| std::env::var_os(HOST_PID_VARIABLE).is_some() && has_package_identity())
}

#[cfg(not(windows))]
#[expect(dead_code, reason = "the breakaway check is only called on Windows")]
pub(crate) fn is_package_copy() -> bool {
    false
}
