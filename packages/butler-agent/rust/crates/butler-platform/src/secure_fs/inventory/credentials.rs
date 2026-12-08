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
const EXACT: &[&str] = &[
    ".git",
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

pub(crate) fn roots(environment: &HashMap<String, String>) -> Vec<PathBuf> {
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
    if let Some(home) = environment.get("CODEX_HOME") {
        roots.push(PathBuf::from(home).join("auth.json"));
    }
    roots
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
