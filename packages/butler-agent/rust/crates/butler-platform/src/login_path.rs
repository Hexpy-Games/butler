//! The PATH the user's login shell sets. An App started from the Dock or a
//! login job inherits a minimal PATH; programs the user installed where only
//! their shell profile looks (for example a per-user bin folder) are found by
//! adding the directories that shell adds. Windows GUI apps already inherit
//! the user's PATH, so there is nothing to add there.

use std::ffi::{OsStr, OsString};
use std::time::Duration;

#[cfg(unix)]
mod unix;
#[cfg(unix)]
use unix as sys;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as sys;

/// Whether this host reads a login shell's PATH (Unix) or not (Windows).
pub const READS_LOGIN_SHELL: bool = sys::READS_LOGIN_SHELL;

/// This process's PATH followed by the directories the user's login shell
/// (`$SHELL`) adds that it does not have yet. `None` when there is nothing
/// to add: on Windows, without `SHELL`, when the shell fails, prints no
/// PATH or does not finish within `timeout`, or adds no new directory.
/// The caller then keeps its inherited PATH.
pub async fn user_search_path(timeout: Duration) -> Option<OsString> {
    let login = sys::login_shell_path(timeout).await?;
    merge(std::env::var_os("PATH").as_deref(), &login)
}

/// Inherited entries first, in order, then each login entry that is not
/// empty and not already present (compared as `Path`). `None` when the
/// login PATH adds nothing or `join_paths` refuses an entry.
fn merge(inherited: Option<&OsStr>, login: &OsStr) -> Option<OsString> {
    let mut paths: Vec<_> = inherited
        .into_iter()
        .flat_map(std::env::split_paths)
        .collect();
    let inherited_len = paths.len();
    for dir in std::env::split_paths(login) {
        if !dir.as_os_str().is_empty() && !paths.contains(&dir) {
            paths.push(dir);
        }
    }
    if paths.len() == inherited_len {
        return None;
    }
    std::env::join_paths(paths).ok()
}
