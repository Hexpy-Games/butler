//! The program an external CLI runs from, and the PATH its processes get.

use std::ffi::{OsStr, OsString};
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

/// The `CLAUDE*` variables passed on. Hundreds of others exist, most of them
/// undocumented, and some load plugins or make claude skip its hooks.
const KEPT: [&str; 22] = [
    // Sign-in.
    "CLAUDE_CONFIG_DIR",
    "CLAUDE_SECURESTORAGE_CONFIG_DIR",
    "CLAUDE_CODE_OAUTH_TOKEN",
    "CLAUDE_CODE_OAUTH_REFRESH_TOKEN",
    "CLAUDE_CODE_OAUTH_SCOPES",
    // Certificates.
    "CLAUDE_CODE_CERT_STORE",
    "CLAUDE_CODE_CLIENT_CERT",
    "CLAUDE_CODE_CLIENT_KEY",
    "CLAUDE_CODE_CLIENT_KEY_PASSPHRASE",
    "CLAUDE_CODE_DISABLE_MTLS_RELOAD_ON_STALE_CONNECTION",
    "CLAUDE_CODE_DISABLE_LOOPED_CROSS_CERT_DROP",
    "CLAUDE_CODE_DISABLE_SELF_NAMED_CERT_DROP",
    // Proxy and network.
    "CLAUDE_CODE_HTTP_PROXY",
    "CLAUDE_CODE_HTTPS_PROXY",
    "CLAUDE_CODE_PROXY_RESOLVES_HOSTS",
    "CLAUDE_CODE_DISABLE_PROXY_SCHEME_REPAIR",
    "CLAUDE_CODE_DISABLE_RESPONSE_COMPRESSION",
    "CLAUDE_CODE_GZIP_REQUEST_BODIES",
    "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC",
    // Windows shells.
    "CLAUDE_CODE_GIT_BASH_PATH",
    "CLAUDE_CODE_USE_POWERSHELL_TOOL",
    // Temp folder.
    "CLAUDE_CODE_TMPDIR",
];

fn withheld(name: &OsStr) -> bool {
    const PREFIXES: [&str; 2] = ["BUTLER_", "ANTHROPIC_"];
    const NAMES: [&str; 3] = ["OPENAI_API_KEY", "BRAVE_SEARCH_API_KEY", "TAVILY_API_KEY"];
    let name = name.to_string_lossy().to_ascii_uppercase();
    if name.starts_with("CLAUDE") || name.starts_with("CCR_") {
        return !KEPT.contains(&name.as_str());
    }
    NAMES.contains(&name.as_str()) || PREFIXES.iter().any(|prefix| name.starts_with(prefix))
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
