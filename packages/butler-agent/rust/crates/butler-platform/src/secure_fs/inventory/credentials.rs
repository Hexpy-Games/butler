//! Shared credential names and host-specific credential stores.
use std::{collections::HashMap, path::PathBuf};

// SSH/GPG keys, cloud/cluster logins, package registries and HTTP/Git passwords.
const COMMON_ROOTS: &[&str] = &[
    ".ssh",
    ".gnupg",
    ".aws",
    ".kube",
    ".docker",
    ".azure",
    ".netrc",
    ".git-credentials",
    ".npmrc",
    ".pypirc",
    ".cargo/credentials",
    ".cargo/credentials.toml",
    ".config/gcloud",
    ".config/gh",
    ".codex/auth.json",
];
// Files a shell runs on its own, at login, start or exit (fish and pwsh
// autoload whole folders).
const STARTUP_ROOTS: &[&str] = &[
    ".profile",
    ".bashrc",
    ".bash_profile",
    ".bash_login",
    ".bash_logout",
    ".zshenv",
    ".zprofile",
    ".zshrc",
    ".zlogin",
    ".zlogout",
    ".config/fish",
    ".config/powershell",
];
const EXACT: &[&str] = &[
    ".ssh",
    ".gnupg",
    ".project-ledger",
    "chatgpt-oauth.json",
    "credentials.json",
    "secrets.json",
    "id_rsa",
    "id_ed25519",
];
const PREFIXES: &[&str] = &[".env"];
const SUFFIXES: &[&str] = &[".pem", ".key"];

/// Whether a project path component names private metadata or credentials.
pub fn secret_name(name: &str) -> bool {
    let name = name.as_bytes();
    EXACT
        .iter()
        .any(|exact| name.eq_ignore_ascii_case(exact.as_bytes()))
        || PREFIXES.iter().any(|prefix| {
            name.get(..prefix.len())
                .is_some_and(|part| part.eq_ignore_ascii_case(prefix.as_bytes()))
        })
        || SUFFIXES.iter().any(|suffix| {
            name.get(name.len().saturating_sub(suffix.len())..)
                .is_some_and(|part| part.eq_ignore_ascii_case(suffix.as_bytes()))
        })
}

pub(crate) fn secret_roots(environment: &HashMap<String, String>) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Some(home) = environment
        .get("HOME")
        .or_else(|| environment.get("USERPROFILE"))
    {
        let home = PathBuf::from(home);
        roots.extend(COMMON_ROOTS.iter().map(|name| home.join(name)));
        #[cfg(target_os = "linux")]
        roots.extend([".local/share/keyrings", ".password-store"].map(|name| home.join(name)));
        #[cfg(target_os = "macos")]
        roots.push(home.join("Library/Keychains"));
        #[cfg(windows)]
        roots.push(home.join("_netrc"));
    }
    #[cfg(windows)]
    {
        if let Some(app) = environment.get("APPDATA") {
            let app = PathBuf::from(app);
            roots.extend(
                [
                    "Microsoft\\Credentials",
                    "Microsoft\\Protect",
                    "gh",
                    "GitHub CLI",
                    "gcloud",
                ]
                .map(|name| app.join(name)),
            );
        }
        if let Some(local) = environment.get("LOCALAPPDATA") {
            roots.push(PathBuf::from(local).join("Microsoft\\Credentials"));
        }
    }
    let data = environment
        .get("BUTLER_DATA")
        .map(PathBuf::from)
        .or_else(|| {
            environment
                .get("HOME")
                .map(|home| PathBuf::from(home).join(".butler"))
        });
    if let Some(data) = &data {
        roots.extend(
            crate::data_paths::CREDENTIAL_ROOTS
                .iter()
                .map(|path| data.join(path)),
        );
        // These general product settings also cover externally stored logins.
        // Relative Butler profile paths resolve under the configured data root.
        if let Some(path) = environment
            .get("BUTLER_CHATGPT_AUTH_DIR")
            .filter(|path| !path.is_empty())
        {
            roots.push(data.join(path));
        }
    }
    if let Some(path) = environment
        .get("CODEX_AUTH_JSON")
        .filter(|path| !path.is_empty())
    {
        let path = PathBuf::from(path);
        roots.push(std::env::current_dir().map_or_else(|_| path.clone(), |cwd| cwd.join(&path)));
    }
    if let Some(path) = environment
        .get("BUTLER_APP_LOCAL_AUTH_FILE")
        .filter(|path| !path.is_empty())
    {
        let path = PathBuf::from(path);
        roots.push(std::env::current_dir().map_or_else(|_| path.clone(), |cwd| cwd.join(&path)));
    }
    if let Some(home) = environment.get("CODEX_HOME") {
        roots.push(PathBuf::from(home).join("auth.json"));
    }
    roots
}

/// Sandbox-only read policy for Butler's own data: deny `data`, allow back
/// `readable` and the admitted `attachments` in `message_files`, deny again
/// `redenied` and `app_profiles`. Never feeds the
/// credential snapshot (it may name large folders). Windows reads reach only
/// granted roots, so data is never readable there to begin with; only the
/// re-denials under a granted root apply.
pub(crate) struct DataReadPolicy {
    #[cfg(not(windows))]
    pub data: Option<PathBuf>,
    #[cfg(not(windows))]
    pub readable: Vec<PathBuf>,
    #[cfg(not(windows))]
    pub message_files: Option<PathBuf>,
    #[cfg(not(windows))]
    pub attachments: Vec<String>,
    pub redenied: Vec<PathBuf>,
    pub app_profiles: Vec<PathBuf>,
}

pub(crate) fn data_read_policy(environment: &HashMap<String, String>) -> DataReadPolicy {
    let data = environment
        .get("BUTLER_DATA")
        .map(PathBuf::from)
        .or_else(|| {
            environment
                .get("HOME")
                .map(|home| PathBuf::from(home).join(".butler"))
        });
    let under = |paths: &[&str]| -> Vec<PathBuf> {
        data.iter()
            .flat_map(|data| paths.iter().map(|path| data.join(path)))
            .collect()
    };
    #[cfg(not(windows))]
    let readable = under(crate::data_paths::COMMAND_READABLE);
    let redenied = under(crate::data_paths::COMMAND_REDENIED);
    let mut app_profiles = Vec::new();
    if let Some(path) = environment
        .get("BUTLER_APP_ELECTRON_USER_DATA_DIR")
        .filter(|path| !path.is_empty())
    {
        app_profiles.push(PathBuf::from(path));
    } else {
        #[cfg(target_os = "macos")]
        if let Some(home) = environment.get("HOME") {
            app_profiles.push(PathBuf::from(home).join("Library/Application Support/Butler"));
        }
        #[cfg(target_os = "linux")]
        if let Some(home) = environment.get("HOME") {
            app_profiles.push(PathBuf::from(home).join(".config/Butler"));
        }
        #[cfg(windows)]
        if let Some(app) = environment.get("APPDATA") {
            app_profiles.push(PathBuf::from(app).join("Butler"));
        }
    }
    DataReadPolicy {
        #[cfg(not(windows))]
        message_files: data
            .as_ref()
            .map(|data| data.join(crate::data_paths::MESSAGE_FILES)),
        #[cfg(not(windows))]
        attachments: environment
            .get(crate::data_paths::ATTACHMENT_IDS_ENV)
            .into_iter()
            .flat_map(|ids| ids.split(','))
            .filter(|id| {
                !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
            })
            .map(str::to_owned)
            .collect(),
        #[cfg(not(windows))]
        data,
        #[cfg(not(windows))]
        readable,
        redenied,
        app_profiles,
    }
}

/// Credential stores and Butler's secrets, then the startup files: the
/// lexical carve-out list ([`SecretInventory`](super::SecretInventory)).
pub(crate) fn roots(environment: &HashMap<String, String>) -> Vec<PathBuf> {
    let mut roots = secret_roots(environment);
    roots.extend(startup_roots(environment));
    roots
}

/// Files and folders that run code at shell start or login. Kernel
/// sandboxes deny writes to them, not reads: every login shell reads them.
pub(crate) fn startup_roots(environment: &HashMap<String, String>) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Some(home) = environment
        .get("HOME")
        .or_else(|| environment.get("USERPROFILE"))
    {
        let home = PathBuf::from(home);
        roots.extend(STARTUP_ROOTS.iter().map(|name| home.join(name)));
        #[cfg(target_os = "macos")]
        roots.push(home.join("Library/LaunchAgents"));
        #[cfg(target_os = "linux")]
        roots.extend([".config/autostart", ".config/systemd/user"].map(|name| home.join(name)));
        #[cfg(windows)]
        for documents in std::iter::once(home.join("Documents")).chain(known_documents()) {
            roots.extend(["PowerShell", "WindowsPowerShell"].map(|name| documents.join(name)));
        }
    }
    #[cfg(windows)]
    if let Some(app) = environment.get("APPDATA") {
        roots.push(PathBuf::from(app).join("Microsoft\\Windows\\Start Menu\\Programs\\Startup"));
    }
    #[cfg(target_os = "macos")]
    if let Some(data) = data_read_policy(environment).data {
        roots.push(data.join("bin"));
    }
    roots
}

/// The Documents known folder (OneDrive may redirect it), read once.
#[cfg(windows)]
fn known_documents() -> Option<PathBuf> {
    use winsafe::{SHGetKnownFolderPath, co};
    static DOCUMENTS: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    DOCUMENTS
        .get_or_init(|| {
            SHGetKnownFolderPath(&co::KNOWNFOLDERID::Documents, co::KF::DEFAULT, None)
                .ok()
                .map(PathBuf::from)
        })
        .clone()
}

/// OpenSSH's host-verification and connection settings, which are not keys.
/// They stay readable to a credential-denied command only while a live SSH
/// agent (`SSH_AUTH_SOCK`) can authenticate for it; key files never do.
#[cfg(target_os = "macos")]
pub(crate) fn ssh_agent_readable(environment: &HashMap<String, String>) -> Vec<PathBuf> {
    let agent = environment
        .get("SSH_AUTH_SOCK")
        .is_some_and(|socket| !socket.is_empty() && std::path::Path::new(socket).exists());
    match environment.get("HOME") {
        Some(home) if agent => ["known_hosts", "known_hosts2", "config"]
            .iter()
            .map(|name| PathBuf::from(home).join(".ssh").join(name))
            .collect(),
        _ => Vec::new(),
    }
}

#[cfg(target_os = "macos")]
pub(crate) fn secret_pattern() -> String {
    fn escape(name: &str) -> String {
        name.replace('.', "\\.")
    }
    EXACT
        .iter()
        .map(|name| escape(name))
        .chain(PREFIXES.iter().map(|name| format!("{}[^/]*", escape(name))))
        .chain(SUFFIXES.iter().map(|name| format!("[^/]*{}", escape(name))))
        .collect::<Vec<_>>()
        .join("|")
}
