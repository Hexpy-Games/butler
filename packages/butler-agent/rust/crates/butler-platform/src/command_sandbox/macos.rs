//! The macOS seatbelt: `sandbox-exec` with an inline profile.

use std::path::Path;

use super::{Invocation, ProtectError, Protection, SandboxError};

const SANDBOX_EXEC: &str = "/usr/bin/sandbox-exec";
/// sandbox-exec refuses more than 64 KiB of constants (1,500 ids already exceed it).
/// Keep the newest attachments first.
const MAX_ATTACHMENTS: usize = 1_000;
/// macOS counts a command as part of the app that started Butler, so the
/// app's microphone consent would let it record without a prompt.
const DENY_MICROPHONE: &str = "(deny device-microphone)";

pub(super) fn read_only_contained(
    invocation: Invocation,
    environment: &std::collections::HashMap<String, String>,
    denied: &[&Path],
    allowed: &[&Path],
) -> Result<Invocation, SandboxError> {
    let mut profile = [
        "(version 1)",
        "(allow default)",
        DENY_MICROPHONE,
        "(deny file-write*)",
        "(allow file-write-data (literal \"/dev/null\"))",
    ]
    .join("\n");
    // Read roots open no Unix sockets: only the project and write roots of a
    // project-write run do (a read grant is never a socket grant).
    deny_unix_sockets(&mut profile, environment, &[])?;
    // The data deny below follows this loop: `denied` paths inside a readable
    // data folder are not protected by ordering (callers pass none today).
    for (action, roots) in [("deny", denied), ("allow", allowed)] {
        for root in roots {
            let real = crate::secure_fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
            for path in [*root, real.as_path()] {
                let quoted = serde_json::to_string(&path.to_string_lossy())?;
                profile.push_str(&format!("\n({action} file-read* (subpath {quoted}))"));
            }
        }
    }
    deny_butler_data(&mut profile, environment, allowed, false)?;
    // Credentials stay denied even when the admitted project overlaps a store.
    for root in super::credentials::secret_roots(environment) {
        let real = crate::secure_fs::canonicalize(&root).unwrap_or_else(|_| root.clone());
        for path in [&root, &real] {
            let quoted = serde_json::to_string(&path.to_string_lossy())?;
            profile.push_str(&format!("\n(deny file-read* (subpath {quoted}))"));
        }
    }
    for root in allowed {
        let real = crate::secure_fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
        for path in [*root, real.as_path()] {
            deny_project_secrets(&mut profile, path, "file-read*")?;
        }
    }
    Ok(sandboxed(profile, invocation))
}

/// Writes only inside `root` and the `writable` scratch roots, never below
/// `denied`, project metadata or secrets. Seatbelt rules are
/// ordered and the last match wins, so each exclusion follows its allow.
pub(super) fn project_write(
    invocation: Invocation,
    environment: &std::collections::HashMap<String, String>,
    root: &Path,
    extra_roots: &[&Path],
    writable: &[&Path],
    denied: &[&Path],
    _toolchain_roots: Option<&crate::command_sandbox::ToolchainRoots>,
) -> Result<Invocation, SandboxError> {
    let mut profile = [
        "(version 1)",
        "(allow default)",
        DENY_MICROPHONE,
        "(deny file-write*)",
    ]
    .join("\n");
    let rule = |profile: &mut String, rule: &str, paths: &[&Path]| {
        for path in paths {
            let real = crate::secure_fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
            for path in [*path, real.as_path()] {
                let quoted = serde_json::to_string(&path.to_string_lossy())?;
                profile.push_str(&format!("\n({rule} (subpath {quoted}))"));
            }
        }
        Ok::<_, SandboxError>(())
    };
    let roots: Vec<_> = std::iter::once(root)
        .chain(extra_roots.iter().copied())
        .collect();
    rule(&mut profile, "allow file-write*", &roots)?;
    rule(&mut profile, "deny file-write*", denied)?;
    rule(&mut profile, "allow file-write*", writable)?;
    profile.push_str("\n(allow file-write-data (literal \"/dev/null\"))");
    deny_butler_data(&mut profile, environment, &roots, false)?;
    for root in roots {
        let real = crate::secure_fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
        for path in [root, real.as_path()] {
            deny_project_secrets(&mut profile, path, "file-write*")?;
            deny_project_secrets(&mut profile, path, "file-read*")?;
        }
    }
    let secrets = super::credentials::secret_roots(environment);
    let startup = super::credentials::startup_roots(environment);
    for credential in &secrets {
        rule(&mut profile, "deny file-read*", &[credential.as_path()])?;
    }
    // Rules are ordered: SSH host verification stays readable while a live
    // agent authenticates, as for approved runs; key files never do.
    for path in super::credentials::ssh_agent_readable(environment) {
        let real = crate::secure_fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
        for path in [&path, &real] {
            let quoted = serde_json::to_string(&path.to_string_lossy())?;
            profile.push_str(&format!("\n(allow file-read* (literal {quoted}))"));
        }
    }
    let mut ancestors = std::collections::BTreeSet::new();
    for root in secrets.iter().chain(&startup) {
        rule(&mut profile, "deny file-write*", &[root.as_path()])?;
        let real = crate::secure_fs::canonicalize(root).unwrap_or_else(|_| root.clone());
        for path in [root, &real] {
            ancestors.extend(path.ancestors().skip(1).map(Path::to_path_buf));
        }
    }
    // Renaming a directory above a root would move it out from under its rule.
    for ancestor in ancestors {
        let quoted = serde_json::to_string(&ancestor.to_string_lossy())?;
        profile.push_str(&format!("\n(deny file-write* (literal {quoted}))"));
    }
    let socket_roots: Vec<_> = std::iter::once(root)
        .chain(extra_roots.iter().copied())
        .chain(writable.iter().copied())
        .collect();
    deny_unix_sockets(&mut profile, environment, &socket_roots)?;
    Ok(sandboxed(profile, invocation))
}

/// Network stays open, and so do Unix sockets below `roots` (the admitted
/// and granted folders, and the command's scratch folders), besides DNS
/// resolution and the user's SSH agent. Other local sockets, such as system
/// daemons like Docker, stay blocked unless their folder is granted. A root
/// equal to or above the home folder opens no sockets: a command that needs
/// a socket under a home-wide folder runs with sandbox "none", which asks once.
fn deny_unix_sockets(
    profile: &mut String,
    environment: &std::collections::HashMap<String, String>,
    roots: &[&Path],
) -> Result<(), SandboxError> {
    profile.push_str("\n(deny network-outbound (remote unix-socket))");
    let mut sockets = vec![std::path::PathBuf::from("/private/var/run/mDNSResponder")];
    if let Some(agent) = environment
        .get("SSH_AUTH_SOCK")
        .filter(|socket| !socket.is_empty())
    {
        let agent = Path::new(agent);
        sockets.push(agent.to_path_buf());
        sockets.push(crate::secure_fs::canonicalize(agent).unwrap_or_else(|_| agent.to_path_buf()));
    }
    for socket in sockets {
        let quoted = serde_json::to_string(&socket.to_string_lossy())?;
        profile.push_str(&format!(
            "\n(allow network-outbound (remote unix-socket (path-literal {quoted})))"
        ));
    }
    let home = environment.get("HOME").map(|home| {
        crate::secure_fs::canonicalize(home).unwrap_or_else(|_| std::path::PathBuf::from(home))
    });
    for root in roots {
        let real = crate::secure_fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
        if home
            .as_ref()
            .is_some_and(|home| crate::secure_fs::path_is_within(home, &real))
        {
            continue;
        }
        for path in [*root, real.as_path()] {
            let quoted = serde_json::to_string(&path.to_string_lossy())?;
            profile.push_str(&format!(
                "\n(allow network-outbound (remote unix-socket (subpath {quoted})))"
            ));
        }
    }
    Ok(())
}

/// Butler's data folder stays unreadable except the folders commands use and
/// the `admitted` roots strictly inside it. Allow the conversation's attachments
/// by id, or the whole attachment folder for approved uncontained runs.
/// Private staging and the App's profile stay denied. `writes` also denies
/// writes and moves of the same paths and renames above them. Follows the
/// profile's own admitted-root allows, so an admitted ancestor never reopens
/// the data folder.
fn deny_butler_data(
    profile: &mut String,
    environment: &std::collections::HashMap<String, String>,
    admitted: &[&Path],
    writes: bool,
) -> Result<(), SandboxError> {
    let policy = super::credentials::data_read_policy(environment);
    let Some(data) = policy.data else {
        return Ok(());
    };
    let real =
        |path: &Path| crate::secure_fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let both = |path: &Path| [path.to_path_buf(), real(path)];
    let push =
        |profile: &mut String, rule: &str, filter: &str, path: &Path| -> Result<(), SandboxError> {
            let quoted = serde_json::to_string(&path.to_string_lossy())?;
            profile.push_str(&format!("\n({rule} ({filter} {quoted}))"));
            Ok(())
        };
    let operations = if writes {
        "file-read* file-write*"
    } else {
        "file-read*"
    };
    for path in both(&data) {
        push(profile, &format!("deny {operations}"), "subpath", &path)?;
    }
    for path in both(&data) {
        for ancestor in path.ancestors() {
            push(profile, "allow file-read-metadata", "literal", ancestor)?;
        }
    }
    for path in policy.readable.iter().flat_map(|path| both(path)) {
        push(profile, &format!("allow {operations}"), "subpath", &path)?;
    }
    if let Some(folder) = &policy.message_files {
        if writes {
            for path in both(folder) {
                push(profile, &format!("allow {operations}"), "subpath", &path)?;
            }
        } else {
            allow_attachments(profile, &real(folder), &policy.attachments)?;
        }
    }
    let real_data = real(&data);
    for root in admitted {
        let real_root = real(root);
        if real_root != real_data && crate::secure_fs::path_is_within(&real_root, &real_data) {
            for path in both(root) {
                push(profile, "allow file-read*", "subpath", &path)?;
            }
        }
    }
    let redenied = policy.redenied.iter().chain(&policy.app_profiles);
    for path in redenied.flat_map(|path| both(path)) {
        push(profile, &format!("deny {operations}"), "subpath", &path)?;
    }
    if writes {
        let mut ancestors = std::collections::BTreeSet::new();
        for path in std::iter::once(&data)
            .chain(&policy.app_profiles)
            .flat_map(|path| both(path))
        {
            ancestors.extend(path.ancestors().skip(1).map(Path::to_path_buf));
        }
        for ancestor in ancestors {
            push(profile, "deny file-write*", "literal", &ancestor)?;
        }
    }
    Ok(())
}

fn allow_attachments(
    profile: &mut String,
    folder: &Path,
    ids: &[String],
) -> Result<(), SandboxError> {
    let folder = regex_escaped(folder);
    for chunk in ids.get(..MAX_ATTACHMENTS).unwrap_or(ids).chunks(10) {
        let pattern = format!(r"^{folder}/({})(\.txt)?$", chunk.join("|"));
        let quoted = serde_json::to_string(&pattern)?;
        profile.push_str(&format!("\n(allow file-read* (regex {quoted}))"));
    }
    Ok(())
}

fn regex_escaped(path: &Path) -> String {
    path.to_string_lossy()
        .chars()
        .fold(String::new(), |mut out, ch| {
            if r"\.^$|?*+()[]{}".contains(ch) {
                out.push('\\');
            }
            out.push(ch);
            out
        })
}

// Seatbelt rules are ordered: these exclusions must follow the project allow.
fn deny_project_secrets(
    profile: &mut String,
    root: &Path,
    operation: &str,
) -> Result<(), SandboxError> {
    let root = regex_escaped(root);
    let names = format!("({})", super::credentials::secret_pattern());
    let names = names
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphabetic() {
                format!("[{ch}{}]", ch.to_ascii_uppercase())
            } else {
                ch.to_string()
            }
        })
        .collect::<String>();
    let pattern = format!("^{root}/(.*/)?{names}(/|$)");
    let quoted = serde_json::to_string(&pattern)?;
    profile.push_str(&format!("\n(deny {operation} (regex {quoted}))"));
    Ok(())
}

pub(super) fn protect_writes(
    invocation: Invocation,
    root: &Path,
) -> Result<Protection, ProtectError> {
    let lexical = root.to_path_buf();
    let real = crate::secure_fs::canonicalize(&lexical).unwrap_or_else(|_| lexical.clone());
    let mut roots = vec![lexical];
    if roots.first() != Some(&real) {
        roots.push(real);
    }
    let mut clauses = Vec::with_capacity(roots.len());
    for root in roots {
        let quoted = serde_json::to_string(&root.to_string_lossy().as_ref())
            .map_err(ProtectError::Profile)?;
        clauses.push(format!("(subpath {quoted})"));
    }
    let profile = format!(
        "(version 1)(allow default)(deny file-write* {})",
        clauses.join(" ")
    );
    Ok(Protection::Enforced(sandboxed(profile, invocation)))
}

/// The user's own access, except that credential roots stay unreadable and
/// unmovable: no reads or writes below them, and no rename of a root or of
/// any directory above it (that would move a secret out from under its rule).
/// Startup files (shell rc files, login items) stay unwritable and unmovable.
/// The kernel resolves links, aliases and case, so no shell is interpreted.
/// `write_protected` keeps the legacy installation-root write denial.
pub(super) fn deny_secret_reads(
    invocation: Invocation,
    environment: &std::collections::HashMap<String, String>,
    write_protected: Option<&Path>,
) -> Result<Invocation, SandboxError> {
    let mut profile = ["(version 1)", "(allow default)", DENY_MICROPHONE].join("\n");
    let both = |path: &Path| {
        let real = crate::secure_fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        [path.to_path_buf(), real]
    };
    deny_butler_data(&mut profile, environment, &[], true)?;
    let mut ancestors = std::collections::BTreeSet::new();
    let secrets = super::credentials::secret_roots(environment);
    let startup = super::credentials::startup_roots(environment);
    let roots = secrets
        .iter()
        .map(|root| (root, "file-read* file-write*"))
        .chain(startup.iter().map(|root| (root, "file-write*")));
    for (root, operations) in roots {
        for path in both(root) {
            let quoted = serde_json::to_string(&path.to_string_lossy())?;
            profile.push_str(&format!("\n(deny {operations} (subpath {quoted}))"));
            ancestors.extend(path.ancestors().skip(1).map(Path::to_path_buf));
        }
    }
    for ancestor in ancestors {
        let quoted = serde_json::to_string(&ancestor.to_string_lossy())?;
        profile.push_str(&format!("\n(deny file-write* (literal {quoted}))"));
    }
    for path in write_protected.map(both).into_iter().flatten() {
        let quoted = serde_json::to_string(&path.to_string_lossy())?;
        profile.push_str(&format!("\n(deny file-write* (subpath {quoted}))"));
    }
    // Seatbelt rules are ordered: this exception follows the denial.
    for path in super::credentials::ssh_agent_readable(environment)
        .iter()
        .flat_map(|path| both(path))
    {
        let quoted = serde_json::to_string(&path.to_string_lossy())?;
        profile.push_str(&format!("\n(allow file-read* (literal {quoted}))"));
    }
    Ok(sandboxed(profile, invocation))
}

/// `invocation` run by `sandbox-exec` under `profile`.
fn sandboxed(profile: String, invocation: Invocation) -> Invocation {
    let mut arguments = vec!["-p".into(), profile, invocation.program];
    arguments.extend(invocation.arguments);
    Invocation {
        program: SANDBOX_EXEC.into(),
        arguments,
        ..Default::default()
    }
}
