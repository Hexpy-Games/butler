//! Frozen Script15 analysis shared by writes and queries in one FTS index.
use std::collections::BTreeSet;
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};
use unicode_script::{Script, UnicodeScript};

const STOP: &[&str] = &[
    "그",
    "그때",
    "그거",
    "내가",
    "우리가",
    "뭐",
    "어떤",
    "어떻게",
    "언제",
    "어디",
    "다시",
    "했던",
    "했었지",
    "했지",
    "좀",
    "알려줘",
    "찾아줘",
    "있던",
    "있었던",
];

fn runs(text: &str) -> Vec<(String, Script)> {
    let mut words = Vec::new();
    let mut seen = BTreeSet::new();
    let mut run = String::new();
    let mut previous = Script::Common;
    for c in text.chars() {
        let mark = is_combining_mark(c);
        let kind = if mark && !run.is_empty() {
            previous
        } else {
            c.script()
        };
        if !c.is_alphanumeric() && !mark || !run.is_empty() && kind != previous {
            if !run.is_empty() && seen.insert(run.clone()) {
                words.push((std::mem::take(&mut run), previous));
            }
            run.clear();
        }
        if c.is_alphanumeric() || mark {
            run.push(c);
            previous = kind;
        }
    }
    if !run.is_empty() && seen.insert(run.clone()) {
        words.push((run, previous));
    }
    words
}

/// Strong tokens. A recall query also collects its weak ones in `weak` (see
/// [`recall_query`]); without it one-character words keep their prior analysis.
fn tokens(text: &str, query: bool, weak: Option<&mut Vec<String>>) -> Vec<String> {
    if text.is_ascii() {
        return ascii_tokens(text);
    }
    unicode_tokens(text, query, weak)
}

// ASCII is already NFKC/NFD stable; Latin letters and Common digits are distinct runs.
fn ascii_tokens(text: &str) -> Vec<String> {
    let mut seen = BTreeSet::new();
    let mut tokens = Vec::new();
    for run in text.as_bytes().chunk_by(|a, b| {
        a.is_ascii_alphabetic() == b.is_ascii_alphabetic()
            && a.is_ascii_digit() == b.is_ascii_digit()
    }) {
        if !run.first().is_some_and(u8::is_ascii_alphanumeric) {
            continue;
        }
        let token: String = run
            .iter()
            .map(|byte| char::from(byte.to_ascii_lowercase()))
            .collect();
        if seen.insert(token.clone()) {
            tokens.push(token);
        }
    }
    tokens
}

fn unicode_tokens(text: &str, query: bool, mut weak: Option<&mut Vec<String>>) -> Vec<String> {
    let normalized = super::unicode::case_fold(&text.nfkc().collect::<String>());
    let single = normalized.chars().filter(|c| grams(c.script())).count() == 1;
    let mut tokens = Vec::new();
    for (mut run, kind) in runs(&normalized) {
        let chars = run.chars().collect::<Vec<_>>();
        let stop = kind == Script::Hangul && STOP.contains(&run.as_str());
        // A one-character word of a character-indexed script is a weak recall
        // term: indexed as a unigram, it ranks but never matches on its own.
        if let Some(weak) = weak.as_deref_mut()
            && query
            && !single
            && !stop
            && grams(kind)
            && chars.len() == 1
        {
            unigrams(weak, &chars);
            continue;
        }
        if kind == Script::Hangul && (stop || chars.len() < 2) && (!single || !query) {
            if !query {
                unigrams(&mut tokens, &chars);
            }
            continue;
        }
        if matches!(kind, Script::Latin | Script::Cyrillic | Script::Greek) {
            run = run.nfd().filter(|c| !is_combining_mark(*c)).collect();
        }
        tokens.push(run);
        if grams(kind) {
            // Distinct words retain repeated bigrams, matching research ko2 weighting.
            for (left, right) in chars.iter().zip(chars.iter().skip(1)) {
                tokens.push(format!("cjk{:x}x{:x}", *left as u32, *right as u32));
            }
            if !query || single {
                unigrams(&mut tokens, &chars);
            }
        }
    }
    tokens
}

fn unigrams(tokens: &mut Vec<String>, chars: &[char]) {
    tokens.extend(chars.iter().map(|c| format!("uni{:x}", *c as u32)));
}

fn grams(kind: Script) -> bool {
    matches!(
        kind,
        Script::Hangul
            | Script::Han
            | Script::Hiragana
            | Script::Katakana
            | Script::Thai
            | Script::Lao
            | Script::Khmer
            | Script::Myanmar
            | Script::Tibetan
            | Script::Tai_Le
            | Script::New_Tai_Lue
            | Script::Tai_Tham
            | Script::Tai_Viet
            | Script::Balinese
            | Script::Javanese
            | Script::Sundanese
    )
}

pub(super) fn field(text: &str) -> String {
    tokens(text, false, None).join(" ")
}

/// The OR-joined FTS5 terms of a query (App search).
pub(super) fn query(text: &str) -> String {
    tokens(text, true, None)
        .into_iter()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .map(|token| format!("\"{token}\""))
        .collect::<Vec<_>>()
        .join(" OR ")
}

/// The FTS5 expression of a recall cue. Strong tokens match alone (OR). Weak
/// tokens, one-character words of character-indexed scripts, are too common to
/// match alone: all of them together match, and beside a strong token each one
/// adds rank.
pub(super) fn recall_query(text: &str) -> String {
    let mut weak = Vec::new();
    let strong = tokens(text, true, Some(&mut weak))
        .into_iter()
        .collect::<BTreeSet<_>>();
    let weak = weak
        .into_iter()
        .filter(|token| !strong.contains(token))
        .collect::<BTreeSet<_>>();
    let any = |set: &BTreeSet<String>, operator: &str| {
        set.iter()
            .map(|token| format!("\"{token}\""))
            .collect::<Vec<_>>()
            .join(operator)
    };
    match (strong.is_empty(), weak.is_empty()) {
        (true, true) => String::new(),
        (false, true) => any(&strong, " OR "),
        (true, false) => any(&weak, " AND "),
        (false, false) => {
            let strong = any(&strong, " OR ");
            let together = if weak.len() > 1 {
                format!(" OR ({})", any(&weak, " AND "))
            } else {
                String::new()
            };
            format!(
                "{strong}{together} OR (({}) AND ({strong}))",
                any(&weak, " OR ")
            )
        }
    }
}
