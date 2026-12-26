//! The PATH and environment the user's own command line programs get.

use std::ffi::{OsStr, OsString};
use std::time::Duration;

use butler_platform::login_path;
use tokio::sync::Mutex;

/// How long the login shell may take to print its PATH.
const LOGIN_SHELL_TIMEOUT: Duration = Duration::from_secs(15);

static SEARCH_PATH: Mutex<Option<Option<OsString>>> = Mutex::const_new(None);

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

pub(crate) fn withheld(name: &OsStr) -> bool {
    const PREFIXES: [&str; 2] = ["BUTLER_", "ANTHROPIC_"];
    const NAMES: [&str; 3] = ["OPENAI_API_KEY", "BRAVE_SEARCH_API_KEY", "TAVILY_API_KEY"];
    let name = name.to_string_lossy().to_ascii_uppercase();
    if name.starts_with("CLAUDE") || name.starts_with("CCR_") {
        return !KEPT.contains(&name.as_str());
    }
    NAMES.contains(&name.as_str()) || PREFIXES.iter().any(|prefix| name.starts_with(prefix))
}

/// [`withheld`], and what it keeps for one command line program only: no
/// other program gets that one's sign-in or settings.
pub(crate) fn withheld_from_other_programs(name: &OsStr) -> bool {
    let upper = name.to_string_lossy().to_ascii_uppercase();
    withheld(name) || KEPT.contains(&upper.as_str())
}

/// The inherited PATH merged with the login shell's, read once; `None`: the
/// login shell adds nothing.
pub(crate) async fn cached_search_path() -> Option<OsString> {
    let mut cached = SEARCH_PATH.lock().await;
    if cached.is_none() {
        *cached = Some(login_path::user_search_path(LOGIN_SHELL_TIMEOUT).await);
    }
    cached.clone().flatten()
}

/// Reads the login shell's PATH again (the user's 다시 확인), so a PATH
/// line the user added since is used.
pub async fn refresh_cli_search_path() {
    let mut cached = SEARCH_PATH.lock().await;
    *cached = Some(login_path::user_search_path(LOGIN_SHELL_TIMEOUT).await);
}
