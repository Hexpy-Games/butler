//! The program an external CLI runs from, and the PATH its processes get.

use std::ffi::OsString;
use std::path::{PathBuf, absolute};

use butler_platform::launcher;

use crate::workspace::{cached_search_path, withheld};

/// One external CLI as every probe and launch runs it.
#[derive(Clone, Debug)]
pub struct CliProgram {
    program: OsString,
    search_path: Option<OsString>,
}

impl CliProgram {
    /// A command for this CLI: the resolved program, with the merged PATH.
    /// Not passed on: Butler's own keys, variables that bill something other
    /// than the user's sign-in, and every `CLAUDE*` or `CCR_` variable that
    /// is not needed to sign in or connect.
    pub fn command(&self) -> tokio::process::Command {
        let mut command = tokio::process::Command::new(&self.program);
        for (name, _) in std::env::vars_os() {
            if withheld(&name) {
                command.env_remove(name);
            }
        }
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
