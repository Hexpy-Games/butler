use super::{AccessDecision, GrantUse, TargetScope};
use crate::btcc::authority::approval::command_words::{
    normalize_prefix, plain_program, program, read_only, rule_script, segment_prefix, segments,
};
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

pub fn rule_verdict(command: &str, rules: &[CommandRule]) -> RuleVerdict {
    let (command, parsable) = rule_script(command);
    if rules.is_empty() {
        return RuleVerdict::NoRule;
    }
    let denies = |words: Vec<String>| {
        let mut words = words;
        if let Some(first) = words.first_mut() {
            *first = program(first);
        }
        rules
            .iter()
            .any(|rule| rule.effect == RuleEffect::Deny && words.starts_with(&rule.prefix))
    };
    let parsed = parsable.then(|| segments(command)).flatten();
    if match &parsed {
        Some(parsed) => parsed
            .iter()
            .any(|words| denies(words.iter().map(|word| word.text.clone()).collect())),
        None => first_word_denies(command, &denies),
    } {
        return RuleVerdict::Deny;
    }
    let Some(parsed) = parsed.filter(|parsed| parsed.iter().all(|words| plain_program(words)))
    else {
        return if scan_denies(command, rules) {
            RuleVerdict::Deny
        } else {
            RuleVerdict::NoRule
        };
    };
    let mut matched = false;
    for (index, words) in parsed.into_iter().enumerate() {
        if !read_only(&words, index == 0) {
            let Some(prefix) = segment_prefix(&words) else {
                return RuleVerdict::NoRule;
            };
            if !rules
                .iter()
                .any(|rule| rule.effect == RuleEffect::Allow && rule.prefix == prefix)
            {
                return RuleVerdict::NoRule;
            }
            matched = true;
        }
    }
    if matched {
        RuleVerdict::Allow
    } else {
        RuleVerdict::NoRule
    }
}

fn first_word_denies(command: &str, denies: &impl Fn(Vec<String>) -> bool) -> bool {
    command.split(['|', '&', ';', '\n']).any(|segment| {
        denies(
            segment
                .split([' ', '\t'])
                .filter(|word| !word.is_empty())
                .map(|word| word.replace(['\'', '"'], ""))
                .collect(),
        )
    })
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
        "command_prefix" => normalize_prefix(pattern)
            .map(|prefix| Some(prefix.join(" ")))
            .ok_or("prefix_invalid"),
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

#[cfg(test)]
pub(super) mod tests;
