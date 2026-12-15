use std::ffi::OsString;
use std::time::Duration;

pub(super) const READS_LOGIN_SHELL: bool = false;

#[expect(clippy::unused_async, reason = "matches the Unix login shell reader")]
pub(super) async fn login_shell_path(_timeout: Duration) -> Option<OsString> {
    None
}
