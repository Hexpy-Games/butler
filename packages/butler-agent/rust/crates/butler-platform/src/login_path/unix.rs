use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use process_wrap::tokio::{CommandWrap, ProcessSession};
use tokio::process::Command;

use crate::process_control::{self, GroupSignal};

pub(super) const READS_LOGIN_SHELL: bool = true;
const MARK: &str = "__BUTLER_LOGIN_PATH__";

pub(super) async fn login_shell_path(timeout: Duration) -> Option<OsString> {
    let shell = std::env::var_os("SHELL")?;
    if !Path::new(&shell).is_absolute() {
        return None;
    }
    let mut command = Command::new(shell);
    command
        .args([
            "-i",
            "-l",
            "-c",
            &format!("printf '%s%s%s' {MARK} \"$PATH\" {MARK}"),
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    let child = CommandWrap::from(command)
        .wrap(ProcessSession)
        .spawn()
        .ok()?;
    let pid = child.id();
    let output = match tokio::time::timeout(timeout, Box::into_pin(child.wait_with_output())).await
    {
        Ok(output) => output.ok()?,
        Err(_) => {
            if let Some(pid) = pid {
                let _ = process_control::signal_group(pid, GroupSignal::Kill);
            }
            return None;
        }
    };
    Some(OsString::from_vec(between_marks(&output.stdout)?.to_vec()))
}

fn between_marks(output: &[u8]) -> Option<&[u8]> {
    let mark = MARK.as_bytes();
    let start = output
        .windows(mark.len())
        .position(|window| window == mark)?;
    let tail = output.get(start + mark.len()..)?;
    let end = tail.windows(mark.len()).position(|window| window == mark)?;
    tail.get(..end).filter(|path| !path.is_empty())
}
