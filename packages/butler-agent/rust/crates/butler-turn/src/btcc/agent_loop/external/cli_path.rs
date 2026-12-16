//! The program an external CLI runs from, and the PATH its processes get.

use std::ffi::OsString;
use std::path::{PathBuf, absolute};

use butler_platform::{launcher, login_path};
use tokio::sync::Mutex;

use super::cli_status::PROBE_TIMEOUT;

static SEARCH_PATH: Mutex<Option<Option<OsString>>> = Mutex::const_new(None);

/// One external CLI as every probe and launch runs it.
#[derive(Clone, Debug)]
pub struct CliProgram {
    program: OsString,
    search_path: Option<OsString>,
}

impl CliProgram {
    /// A command for this CLI: the resolved program, with the merged PATH.
    pub fn command(&self) -> tokio::process::Command {
        let mut command = tokio::process::Command::new(&self.program);
        if let Some(path) = &self.search_path {
            command.env("PATH", path);
        }
        command
    }
}

/// Resolves the CLI of `provider_id` (`claude-subscription` or `agy`);
/// `None` for other providers.
pub async fn cli_program(provider_id: &str) -> Option<CliProgram> {
    let (env_var, name) = match provider_id {
        "claude-subscription" => ("BUTLER_CLAUDE_BIN", "claude"),
        "agy" => ("BUTLER_AGY_BIN", "agy"),
        _ => return None,
    };
    let search_path = cached_search_path().await;
    let program = std::env::var(env_var)
        .ok()
        .filter(|value| !value.trim().is_empty())
        .map(OsString::from)
        .or_else(|| {
            let path = search_path.as_deref()?;
            let found = launcher::find_executable_in(name, Some(path))?;
            absolute(found).ok().map(PathBuf::into_os_string)
        })
        .unwrap_or_else(|| OsString::from(name));
    Some(CliProgram {
        program,
        search_path,
    })
}

async fn cached_search_path() -> Option<OsString> {
    let mut cached = SEARCH_PATH.lock().await;
    if cached.is_none() {
        *cached = Some(login_path::user_search_path(PROBE_TIMEOUT).await);
    }
    cached.clone().flatten()
}

/// Reads the login shell's PATH again (the user's 다시 확인), so a PATH
/// line the user added since is used.
pub async fn refresh_cli_search_path() {
    let mut cached = SEARCH_PATH.lock().await;
    *cached = Some(login_path::user_search_path(PROBE_TIMEOUT).await);
}
