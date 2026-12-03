//! Source run_command Project Ledger command guard. This is lexical command
//! screening before the registered process owner, not a shell interpreter.

mod trust;

use butler_core::public_text::fixed_regex;
use std::path::{Component, Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;
use serde_json::{Value, json};

static WRITE_HINT: LazyLock<Regex> = LazyLock::new(|| {
    fixed_regex(
        r#"(?s)(?:^|[\s;&|])(?:cat|printf|echo)\b.*>{1,2}\s*|(?:^|[\s;&|])tee(?:\s+-a)?\s+|(?:^|[\s;&|])(?:touch|mkdir|rm|mv|cp|truncate|install|rsync)\b|(?:^|[\s;&|])dd\b[^;&|]*\bof=|(?:^|[\s;&|])(?:sed|perl)\s+-i\b|(?:^|[\s;&|])find\b.*\s-delete(?:\s|$)|\b(?:writeFileSync|writeFile|appendFileSync|appendFile|createWriteStream|write_text|rmSync|unlinkSync|rmdirSync|renameSync|copyFileSync|cpSync|mkdirSync)\b|\bopen\s*\([^)]*,\s*['"][wax]"#,
    )
});
static REDIRECT: LazyLock<Regex> = LazyLock::new(|| {
    fixed_regex(r#"(?:^|[^\-=>&<])(?:\d?>{1,2}\|?|&>)\s*("[^"]*"|'[^']*'|[^\s;&|<>]+)"#)
});
static FILE_OP: LazyLock<Regex> = LazyLock::new(|| {
    fixed_regex(
        r"(?:^|[\s;&|])(touch|mkdir|rm|mv|cp|truncate|install|rsync|tee|(?i:Set-Content|Add-Content|Out-File|New-Item|Remove-Item|Move-Item|Copy-Item|Rename-Item|Clear-Content|Tee-Object|del|erase|ri|cpi|mi|rni|ni))\b([^;&|<>]*)|(?:^|[\s;&|])(?:sed|perl)\s+-i\b([^;&|]*)",
    )
});
static DD: LazyLock<Regex> =
    LazyLock::new(|| fixed_regex(r#"(?:^|[\s;&|])dd\b[^;&|]*\bof=("[^"]*"|'[^']*'|[^\s;&|]+)"#));
static WORD: LazyLock<Regex> = LazyLock::new(|| fixed_regex(r#""[^"]*"|'[^']*'|\S+"#));
static MENTION: LazyLock<Regex> = LazyLock::new(|| {
    fixed_regex(
        r#"(?:^|[\s"'])(\.project-ledger(?:/[^\s"';&|)]*)?|(?:\$BUTLER_DATA|\$\{BUTLER_DATA\}|~/\.butler)/project-ledger/projects(?:/[^\s"';&|)]*)?|(?:\$HOME|\$\{HOME\})/\.butler/project-ledger/projects(?:/[^\s"';&|)]*)?|/[^\s"']*/project-ledger/projects(?:/[^\s"';&|)]*)?)"#,
    )
});
static QUOTED: LazyLock<Regex> = LazyLock::new(|| {
    fixed_regex(
        r#"["']([^"']*(?:\.project-ledger|project-ledger/projects|\.butler/project-ledger)[^"']*)["']"#,
    )
});
static OPAQUE: LazyLock<Regex> = LazyLock::new(|| {
    fixed_regex(
        r"\b(?:node|bun)\s+(?:-e|--eval)\b|\bpython(?:3|\.exe)?\s+(?:-\w+\s+)*-c\b|\bruby\s+-e\b|\bperl\s+-e\b|\bphp\s+-r\b|\beval\b|base64\s+-d|Buffer\.from|atob\s*\(",
    )
});
static ENCODED: LazyLock<Regex> = LazyLock::new(|| {
    fixed_regex(
        r"\beval\b|\bexec\s*\(|\bcompile\s*\(|base64\b|b64decode|fromhex|codecs\.decode|marshal\b|pickle\b|Buffer\.from|atob\s*\(",
    )
});
static RISK: LazyLock<Regex> = LazyLock::new(|| {
    fixed_regex(
        r"project.?ledger|\.project|\.butler|BUTLER_DATA|HOME|process|cwd|String\.fromCharCode|Buffer\.from|spawn|child_process",
    )
});
static ASYNC: LazyLock<Regex> = LazyLock::new(|| {
    fixed_regex(
        r"\b(?:detached|nohup|setsid|disown|setTimeout|spawn|fork|subprocess|Popen|daemon|start_new_session|multiprocessing)\b|os\.fork",
    )
});

/// How a command reaches the Project Ledger; it decides the next step.
#[derive(Clone, Copy)]
enum Reach {
    /// A recognised write target (redirect, tee, dd, file operation).
    Write,
    /// A mention, path token or opaque program: a read or an unrecognised write.
    Any,
}

/// Whether a candidate is also checked against the data-folder Ledger.
#[derive(Clone, Copy)]
enum DataRoot {
    /// Workspace Ledger only: reads, mentions, quoted tokens, copy sources.
    Off,
    /// A write target inside the data-folder Ledger.
    Within,
    /// A removal or move: also a folder that contains the data-folder Ledger.
    WithinOrAbove,
}

const UPDATE: &str = "`project-ledger record update --id <id> --from FILE|-`";
const CHANGE: &str = "project_ledger_update, project_ledger_create, project_ledger_work_update or project_ledger_task_update";

fn refusal(path: &str, reach: Reach) -> Value {
    let (message, next) = match reach {
        Reach::Write => (
            format!(
                "{path} is a Project Ledger record. run_command cannot change Project Ledger records. Nothing ran."
            ),
            format!("Change the record with {CHANGE}, or {UPDATE}."),
        ),
        Reach::Any => (
            format!(
                "{path} is in the Project Ledger. run_command cannot read or change Project Ledger records. Nothing ran."
            ),
            format!(
                "Read records with project_ledger_list, project_ledger_show or project_ledger_status; change them with {CHANGE}, or {UPDATE}."
            ),
        ),
    };
    json!({"message":message,"protected_path":path,"next_action":next})
}

pub(super) fn guard(
    command: &str,
    cwd: &Path,
    workspace: &Path,
    data: &Path,
    installation_root: Option<&Path>,
    home: Option<&Path>,
) -> Option<Value> {
    let trusted = trust::is_trusted(command, cwd, installation_root);
    let fallback = [
        ".project-ledger",
        "/project-ledger/projects",
        "$HOME/.butler/project-ledger/projects",
    ];
    if !trusted
        && trust::looks_like_cli(command)
        && let Some(value) = first_protected(
            fallback,
            cwd,
            workspace,
            data,
            home,
            Reach::Any,
            DataRoot::Off,
        )
    {
        return Some(value);
    }
    if !trusted && let Some(value) = native_paths(command, cwd, workspace, data, home, Reach::Any) {
        return Some(value);
    }
    let write = writes(command);
    if let Some(value) = first_write(&write, cwd, workspace, data, home) {
        return Some(value);
    }
    if !trusted
        && OPAQUE.is_match(command)
        && (ENCODED.is_match(command) || RISK.is_match(command) && WRITE_HINT.is_match(command))
        && let Some(value) = first_protected(
            fallback,
            cwd,
            workspace,
            data,
            home,
            Reach::Any,
            DataRoot::Off,
        )
    {
        return Some(value);
    }
    if !trusted {
        let mentions = write
            .targets
            .iter()
            .chain(&write.removals)
            .chain(&write.others)
            .map(String::as_str)
            .chain(
                MENTION
                    .captures_iter(command)
                    .filter_map(|c| c.get(1).map(|m| m.as_str())),
            );
        if let Some(value) = first_protected(
            mentions,
            cwd,
            workspace,
            data,
            home,
            Reach::Any,
            DataRoot::Off,
        ) {
            return Some(value);
        }
    }
    None
}

// Regex write hints alone do not cover cmdlets and alias parameter syntax.
fn native_paths(
    command: &str,
    cwd: &Path,
    workspace: &Path,
    data: &Path,
    home: Option<&Path>,
    reach: Reach,
) -> Option<Value> {
    let paths = butler_platform::command_sandbox::path_tokens(command);
    let normalized: Vec<_> = paths
        .iter()
        .map(|path| butler_platform::command_sandbox::normalize_path_token(path))
        .collect();
    first_protected(
        normalized.iter().map(String::as_str),
        cwd,
        workspace,
        data,
        home,
        reach,
        DataRoot::Off,
    )
}

/// Paths a command writes, by how the data-folder Ledger treats them.
#[derive(Default)]
struct Writes {
    /// Redirect, `dd of=`, copy destination and changed-operand targets.
    targets: Vec<String>,
    /// Operands of removing or moving verbs.
    removals: Vec<String>,
    /// Quoted ledger-looking tokens, copy sources and `process.*` hints.
    others: Vec<String>,
}

fn first_write(
    write: &Writes,
    cwd: &Path,
    workspace: &Path,
    data: &Path,
    home: Option<&Path>,
) -> Option<Value> {
    [
        (&write.targets, DataRoot::Within),
        (&write.removals, DataRoot::WithinOrAbove),
        (&write.others, DataRoot::Off),
    ]
    .into_iter()
    .find_map(|(candidates, data_root)| {
        first_protected(
            candidates.iter().map(String::as_str),
            cwd,
            workspace,
            data,
            home,
            Reach::Write,
            data_root,
        )
    })
}

fn writes(command: &str) -> Writes {
    let mut result = Writes::default();
    for captures in REDIRECT
        .captures_iter(command)
        .chain(DD.captures_iter(command))
    {
        if let Some(value) = captures.get(1) {
            result.targets.push(value.as_str().into());
        }
    }
    for captures in FILE_OP.captures_iter(command) {
        let Some(part) = captures.get(2).or_else(|| captures.get(3)) else {
            continue;
        };
        let words: Vec<_> = WORD
            .find_iter(part.as_str())
            .map(|word| word.as_str())
            .filter(|word| !word.bytes().all(|byte| byte.is_ascii_digit()))
            .collect();
        let operands = words.iter().copied().filter(|word| !word.starts_with('-'));
        let verb = captures.get(1).map(|m| m.as_str().to_ascii_lowercase());
        match verb.as_deref() {
            Some("cp" | "install" | "rsync" | "copy-item" | "cpi") => {
                let target = copy_target(&words);
                result.others.extend(
                    operands
                        .filter(|word| Some(*word) != target.as_deref())
                        .map(str::to_owned),
                );
                result.targets.extend(target);
            }
            Some(
                "rm" | "mv" | "remove-item" | "move-item" | "rename-item" | "del" | "erase" | "ri"
                | "mi" | "rni",
            ) => result.removals.extend(operands.map(str::to_owned)),
            _ => result.targets.extend(operands.map(str::to_owned)),
        }
    }
    if !WRITE_HINT.is_match(command) {
        return result;
    }
    result.others.extend(
        QUOTED
            .captures_iter(command)
            .filter_map(|c| c.get(1).map(|v| v.as_str().to_owned())),
    );
    if (command.contains("writeFile")
        || command.contains("appendFile")
        || command.contains("createWriteStream"))
        && ASYNC.is_match(command)
    {
        if command.contains("process.cwd()") {
            result.others.push(".project-ledger".into());
        }
        if command.contains("process.env.BUTLER_DATA") {
            result.others.push("/project-ledger/projects".into());
        }
        if command.contains("process.env.HOME") {
            result
                .others
                .push("$HOME/.butler/project-ledger/projects".into());
        }
    }
    result
}

/// A copy's destination: the word after `-t`, `--target-directory` or a
/// PowerShell `-Destination` prefix, else the last operand.
fn copy_target(words: &[&str]) -> Option<String> {
    for (index, word) in words.iter().enumerate() {
        if let Some(target) = word.strip_prefix("--target-directory=") {
            return Some(target.to_owned());
        }
        if matches!(*word, "-t" | "--target-directory")
            || word.len() >= 3 && "-destination".starts_with(&word.to_ascii_lowercase())
        {
            return words.get(index + 1).map(|target| (*target).to_owned());
        }
    }
    words
        .iter()
        .rev()
        .find(|word| !word.starts_with('-'))
        .map(|word| (*word).to_owned())
}

fn first_protected<'a>(
    candidates: impl IntoIterator<Item = &'a str>,
    cwd: &Path,
    workspace: &Path,
    data: &Path,
    home: Option<&Path>,
    reach: Reach,
    data_root: DataRoot,
) -> Option<Value> {
    for raw in candidates {
        let candidate = raw
            .trim()
            .trim_start_matches(['`', '"', '\''])
            .trim_end_matches(['`', '"', '\'', ',', ';', '|', ')']);
        if candidate.is_empty() {
            continue;
        }
        let Some(path) = resolve(candidate, cwd, data, home) else {
            continue;
        };
        if protected(&path, workspace, data, data_root) {
            return Some(refusal(candidate, reach));
        }
    }
    None
}

pub(super) fn resolve(
    candidate: &str,
    cwd: &Path,
    data: &Path,
    home: Option<&Path>,
) -> Option<PathBuf> {
    let path = if let Some(suffix) = candidate
        .strip_prefix("$BUTLER_DATA/")
        .or_else(|| candidate.strip_prefix("${BUTLER_DATA}/"))
        .or_else(|| candidate.strip_prefix("$env:BUTLER_DATA/"))
        .or_else(|| candidate.strip_prefix("$env:BUTLER_DATA\\"))
    {
        data.join(suffix)
    } else if let Some(suffix) = candidate
        .strip_prefix("$HOME/")
        .or_else(|| candidate.strip_prefix("${HOME}/"))
    {
        home?.join(suffix)
    } else if let Some(suffix) = candidate.strip_prefix("~/") {
        home?.join(suffix)
    } else if candidate.starts_with("/project-ledger/projects/") {
        data.join(candidate.trim_start_matches('/'))
    } else if candidate.starts_with("/.project-ledger/") {
        cwd.join(candidate.trim_start_matches('/'))
    } else if Path::new(candidate).is_absolute() {
        PathBuf::from(candidate)
    } else if candidate.starts_with("project-ledger/projects/") {
        data.join(candidate)
    } else {
        cwd.join(candidate)
    };
    Some(lexical(&path))
}

fn protected(path: &Path, workspace: &Path, data: &Path, data_root: DataRoot) -> bool {
    let target = real_or_nearest(path);
    let within =
        |root: &Path| butler_platform::secure_fs::path_is_within(&target, &real_or_nearest(root));
    let ledger = data.join("project-ledger").join("projects");
    within(&workspace.join(".project-ledger"))
        || match data_root {
            DataRoot::Off => false,
            DataRoot::Within => within(&ledger),
            DataRoot::WithinOrAbove => {
                within(&ledger)
                    || butler_platform::secure_fs::path_is_within(
                        &real_or_nearest(&ledger),
                        &target,
                    )
            }
        }
}

pub(super) fn real_or_nearest(path: &Path) -> PathBuf {
    let mut current = lexical(path);
    let mut suffix = Vec::new();
    loop {
        if let Ok(real) = butler_platform::secure_fs::canonicalize(&current) {
            return suffix
                .into_iter()
                .rev()
                .fold(real, |path, part| path.join(part));
        }
        let Some(name) = current.file_name().map(std::borrow::ToOwned::to_owned) else {
            return lexical(path);
        };
        suffix.push(name);
        if !current.pop() {
            return lexical(path);
        }
    }
}

fn lexical(path: &Path) -> PathBuf {
    let mut result = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                result.pop();
            }
            other => result.push(other.as_os_str()),
        }
    }
    result
}
