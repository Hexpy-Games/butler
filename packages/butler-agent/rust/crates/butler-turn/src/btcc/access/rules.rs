use super::{AccessDecision, GrantUse, TargetScope};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RuleEffect {
    Allow,
    Deny,
}

pub struct CommandRule {
    pub effect: RuleEffect,
    pub prefix: Vec<String>,
}

#[derive(Default)]
pub struct PermissionRules {
    pub commands: Vec<CommandRule>,
    pub folders: Vec<PathBuf>,
    pub read_folders: Vec<PathBuf>,
    pub write_folders: Vec<PathBuf>,
    pub command_folders: Vec<PathBuf>,
    pub folder_entries: Vec<FolderEntry>,
}

#[derive(Clone, Debug)]
pub struct PermissionRuleRow {
    pub rule_id: String,
    pub effect: &'static str,
    pub kind: &'static str,
    pub pattern: String,
    pub owner_session_id: Option<String>,
    pub created_at: String,
}

impl PermissionRuleRow {
    pub fn new(
        effect: &'static str,
        kind: &'static str,
        pattern: String,
        owner_session_id: Option<String>,
        created_at: String,
    ) -> Self {
        let owner = owner_session_id.as_deref().unwrap_or_default();
        let hash = crate::btcc::identity::digest(&format!(
            "{effect}\0{kind}\0{pattern}\0{owner}\0{created_at}"
        ));
        Self {
            rule_id: format!("rule-{}", &hash[..32]),
            effect,
            kind,
            pattern,
            owner_session_id,
            created_at,
        }
    }
}

/// A saved folder rule of one kind: a grant (`ask == false`) or an "always ask".
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderEntry {
    /// The allow kind: `read_folder`, `write_folder` or `command_folder`.
    pub kind: &'static str,
    pub folder: PathBuf,
    pub ask: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RuleVerdict {
    Deny,
    Allow,
    NoRule,
}

/// Deny rules block wherever their words appear; an allow rule matches a
/// command that starts with its whole prefix. The command is never parsed.
pub fn rule_verdict(command: &str, rules: &[CommandRule]) -> RuleVerdict {
    if rules.is_empty() {
        return RuleVerdict::NoRule;
    }
    if scan_denies(command, rules) {
        return RuleVerdict::Deny;
    }
    let command = command.trim_start();
    let allowed = rules.iter().any(|rule| {
        let prefix = rule.prefix.join(" ");
        rule.effect == RuleEffect::Allow
            && !prefix.is_empty()
            && command
                .strip_prefix(&prefix)
                .is_some_and(|rest| rest.chars().next().is_none_or(char::is_whitespace))
    });
    if allowed {
        RuleVerdict::Allow
    } else {
        RuleVerdict::NoRule
    }
}

/// Redirections that join streams or drop output; they write no file.
const STREAM_ONLY: [&str; 6] = [
    "2>&1",
    "1>&2",
    ">&2",
    ">/dev/null",
    "1>/dev/null",
    "2>/dev/null",
];

/// Whether a shell that runs our commands (bash, sh, PowerShell) could read more than one
/// plain command in `line`: a second command, a substitution, or a redirection to a file.
/// An operator counts as text only inside quotes that all of them read alike; any
/// spelling that could move a quote's end in one of them counts as joined. With
/// `quoted_text` false, the operators cmd reads count inside quotes too.
pub fn joins_commands(line: &str, quoted_text: bool) -> bool {
    // Other whitespace stays part of a word, so it must stay visible here.
    let line = line.trim_matches([' ', '\t', '\n']);
    // PowerShell's call operator. A line that starts with `&` is an error in bash.
    let line = line.strip_prefix('&').unwrap_or(line);
    // `@{` is a PowerShell hash literal: its values are statements.
    let ambiguous = ["$(", "${", "$[", "$'", "\\'", "\\\"", "@{"];
    let dash = |c: char| matches!(c, '-' | '\u{2013}'..='\u{2015}');
    let chars: Vec<char> = line.chars().collect();
    if ambiguous.iter().any(|text| line.contains(text))
        || chars.iter().any(|&c| {
            c == '`' || (c.is_control() && c != '\t') || matches!(c, '\u{2018}'..='\u{201f}')
        })
        // PowerShell's stop-parsing token.
        || chars.windows(3).any(|window| {
            matches!(window, [first, second, '%'] if dash(*first) && dash(*second))
        })
    {
        return true;
    }
    // An indexed variable can pass an operator the line does not show.
    if !quoted_text
        && line
            .split_once('$')
            .is_some_and(|(_, rest)| rest.contains('['))
    {
        return true;
    }
    let blank = |c: char| c == ' ' || c == '\t';
    let (mut rest, mut quote, mut starts_word) = (line, None, true);
    while let Some(c) = rest.chars().next() {
        if quote.is_none() && starts_word {
            let word = rest.split(blank).next().unwrap_or_default();
            if STREAM_ONLY.contains(&word) {
                rest = &rest[word.len()..];
                starts_word = false;
                continue;
            }
        }
        match quote {
            Some(open) if c == open => quote = None,
            Some(_) if !quoted_text && matches!(c, '&' | '|' | '<' | '>') => return true,
            None if matches!(c, '\'' | '"') => quote = Some(c),
            None if matches!(c, ';' | '&' | '|' | '<' | '>' | '(' | ')') => return true,
            Some(_) | None => {}
        }
        starts_word = blank(c);
        rest = &rest[c.len_utf8()..];
    }
    quote.is_some()
}

/// The prefix a card saves for `command`: its first word, and the second
/// unless that is an option.
pub(crate) fn rule_prefix_of(command: &str) -> String {
    let mut words = command.split_whitespace();
    let mut prefix = words.next().unwrap_or_default().to_owned();
    if let Some(second) = words.next().filter(|word| !word.starts_with('-')) {
        prefix.push(' ');
        prefix.push_str(second);
    }
    prefix
}

/// A program name as rules compare it: no directory, lowercase, no `.exe`.
fn program(word: &str) -> String {
    let name = word
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    name.strip_suffix(".exe").unwrap_or(&name).to_owned()
}

/// Every token may be a program: cmd.exe/PowerShell escapes and quotes are dropped and the
/// text splits at shell and cmd separators, once keeping `/` and `\` inside tokens and once
/// also splitting there (cmd ends a command name at `/`: `rm/x` runs `rm /x`).
fn scan_denies(command: &str, rules: &[CommandRule]) -> bool {
    let text = command.replace(['^', '`', '"', '\''], "");
    [",;=&|<>()", ",;=&|<>()/\\"].into_iter().any(|separators| {
        let tokens: Vec<&str> = text
            .split(|c: char| c.is_whitespace() || separators.contains(c))
            .filter(|token| !token.is_empty())
            .collect();
        rules
            .iter()
            .filter(|rule| rule.effect == RuleEffect::Deny)
            .any(|rule| {
                let Some((first, rest)) = rule.prefix.split_first() else {
                    return false;
                };
                tokens.iter().enumerate().any(|(i, token)| {
                    program(token) == *first
                        && tokens
                            .get(i + 1..i + 1 + rest.len())
                            .is_some_and(|t| t.iter().eq(rest.iter()))
                })
            })
    })
}

pub fn apply_allow(
    decision: AccessDecision,
    verdict: RuleVerdict,
    scope: TargetScope,
) -> AccessDecision {
    let in_scope = matches!(
        scope,
        TargetScope::ProjectFolder | TargetScope::AllowedFolder
    );
    if verdict == RuleVerdict::Allow && in_scope && decision == AccessDecision::Ask(GrantUse::Honor)
    {
        AccessDecision::Allow
    } else {
        decision
    }
}

pub fn proposal_shape(
    effect: &str,
    kind: &str,
    pattern: &str,
    scope: &str,
) -> Result<Option<String>, &'static str> {
    match kind {
        "command_prefix" => {
            let prefix = rule_prefix_of(pattern);
            if prefix.is_empty() {
                Err("prefix_invalid")
            } else {
                Ok(Some(prefix))
            }
        }
        "folder" if effect == "allow" && scope == "always" => Ok(None),
        "folder" => Err("folder_allow_always_only"),
        _ => Err("prefix_invalid"),
    }
}

/// The stored kind an access key of a folder_access proposal names.
pub fn folder_rule_kind(key: &str, ask: bool) -> Option<&'static str> {
    Some(match (key, ask) {
        ("read", false) => "read_folder",
        ("write", false) => "write_folder",
        ("command", false) => "command_folder",
        ("read", true) => "read_folder_ask",
        ("write", true) => "write_folder_ask",
        ("command", true) => "command_folder_ask",
        _ => return None,
    })
}

/// The allow kind of a folder rule kind, for either form.
pub fn allow_kind(kind: &str) -> Option<&'static str> {
    match kind {
        "read_folder" | "read_folder_ask" => Some("read_folder"),
        "write_folder" | "write_folder_ask" => Some("write_folder"),
        "command_folder" | "command_folder_ask" => Some("command_folder"),
        _ => None,
    }
}

/// Whether the saved entry that governs a path asks: the deepest folder
/// holding it wins, and at the same folder an ask wins over an allow.
pub fn winning_ask<'a>(
    entries: impl IntoIterator<Item = &'a FolderEntry>,
    holds: impl Fn(&PathBuf) -> bool,
) -> bool {
    entries
        .into_iter()
        .filter(|entry| holds(&entry.folder))
        .max_by_key(|entry| (entry.folder.components().count(), entry.ask))
        .is_some_and(|entry| entry.ask)
}

/// Whether a saved read or write ask governs `folder` as admission decides:
/// the nearest entry of that kind over it asks, or such an ask lies inside it.
/// Commands can change files, so no command allow is saved there.
pub fn file_ask_governs(entries: &[FolderEntry], folder: &Path) -> bool {
    use butler_platform::secure_fs::is_within;
    ["read_folder", "write_folder"].iter().any(|kind| {
        let of_kind = || entries.iter().filter(move |entry| entry.kind == *kind);
        winning_ask(of_kind(), |held| is_within(folder, held))
            || of_kind().any(|entry| entry.ask && is_within(&entry.folder, folder))
    })
}

/// Whether Settings hides an allow for `owner` at `target` (resolved against
/// `workspace`): a winning ask of its kind governs that path, so the allow is
/// not used while the ask stands. For a per-call permission (`reaches`), an
/// ask's folder inside its path also hides it, because admission asks for a
/// call that reaches into an asked folder.
/// Call from a blocking worker: it resolves links.
pub fn hidden_by_ask(
    rules: &[PermissionRuleRow],
    owner: &str,
    capability: &str,
    (workspace, target): (&str, &str),
    reaches: bool,
) -> bool {
    // A per-call run_command permission may be a read-only command's, which
    // read entries govern; hide it only when both kinds would ask.
    if reaches
        && capability == "run_command"
        && !hidden_by_ask(rules, owner, "read_file", (workspace, target), true)
    {
        return false;
    }
    let kind = match capability {
        "read_file" | "list_files" | "grep_files" => "read_folder",
        "write_file" | "edit_file" => "write_folder",
        "run_command" | "run_command_remote_observation" => "command_folder",
        _ => return false,
    };
    let entries: Vec<_> = rules
        .iter()
        .filter(|row| row.owner_session_id.as_deref().is_none_or(|o| o == owner))
        .filter(|row| allow_kind(row.kind) == Some(kind))
        .map(|row| FolderEntry {
            kind,
            folder: PathBuf::from(&row.pattern),
            ask: row.effect == "ask",
        })
        .collect();
    if !entries.iter().any(|entry| entry.ask) {
        return false;
    }
    let path = butler_platform::tool_paths::resolve(Path::new(workspace), target)
        .unwrap_or_else(|_| PathBuf::from(target));
    let path = butler_platform::secure_fs::canonicalize(&path).unwrap_or(path);
    winning_ask(&entries, |folder| {
        butler_platform::secure_fs::is_within(&path, folder)
    }) || reaches
        && entries
            .iter()
            .any(|entry| entry.ask && butler_platform::secure_fs::is_within(&entry.folder, &path))
}
