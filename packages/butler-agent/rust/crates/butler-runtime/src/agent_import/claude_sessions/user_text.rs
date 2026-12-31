use super::rows::{Message, Origin, Row, object};

const WRAPPERS: &[&str] = &[
    "system-reminder",
    "task-notification",
    "local-command-caveat",
    "local-command-stdout",
    "local-command-stderr",
    "command-name",
    "command-message",
    "command-args",
    "bash-input",
    "bash-stdout",
    "bash-stderr",
    "teammate-message",
    "cross-session-message",
    "channel",
    "user-prompt-submit-hook",
    "ide-opened-file",
    "ide_opened_file",
    "ide-selection",
    "ide_selection",
];

pub(super) fn visible_user_text(row: &Row<'_>) -> Option<String> {
    if row.is_meta
        || row.is_sidechain
        || row.is_visible_in_transcript_only
        || row.is_compact_summary
        || row.from_connector
        || row.prompt_source.as_deref() == Some("system")
        || row.origin == Origin::Other
    {
        return None;
    }
    let message: Message<'_> = object(row.message?.get().as_bytes())?;
    let mut text = String::new();
    if row.origin == Origin::Peer || row.host_says_not_typed || row.text_not_typed {
        text.push_str("[Not typed by the user]\n");
    }
    let mut kept = false;
    for block in message.blocks() {
        let part = match block.kind.as_deref() {
            Some("text") => strip_wrappers(block.text.as_deref().unwrap_or_default()),
            Some("image") => "[image]",
            _ => continue,
        };
        if !part.is_empty() {
            if kept {
                text.push_str("\n\n");
            }
            text.push_str(part);
            kept = true;
        }
    }
    kept.then_some(text)
}

fn strip_wrappers(mut text: &str) -> &str {
    loop {
        let start = text.trim_start();
        let end = text.trim_end();
        if start.is_empty() {
            return "";
        }
        if let Some(tag) = WRAPPERS.iter().copied().find(|tag| opening(start, tag)) {
            text = after_wrapper(start, tag).unwrap_or_default().trim_start();
        } else if let Some(tag) = end
            .strip_suffix('>')
            .and_then(|end| end.rsplit_once("</"))
            .map(|(_, tag)| tag)
            .filter(|tag| WRAPPERS.contains(tag))
        {
            let Some((index, _)) = end.match_indices('<').find(|&(index, _)| {
                let suffix = &end[index..];
                opening(suffix, tag)
                    && after_wrapper(suffix, tag)
                        .unwrap_or_default()
                        .trim()
                        .is_empty()
            }) else {
                return text;
            };
            text = end[..index].trim_end();
        } else {
            return text;
        }
    }
}

fn opening(text: &str, tag: &str) -> bool {
    text.strip_prefix('<')
        .and_then(|text| text.strip_prefix(tag))
        .is_some_and(|suffix| {
            suffix.starts_with('>')
                || suffix.starts_with("/>")
                || suffix.starts_with(char::is_whitespace)
        })
}

fn after_wrapper<'a>(text: &'a str, tag: &str) -> Option<&'a str> {
    let closing = format!("</{tag}>");
    let mut depth = 1;
    for (index, _) in text.match_indices('<').skip(1) {
        let rest = text.get(index..)?;
        if rest.starts_with(&closing) {
            depth -= 1;
            if depth == 0 {
                return text.get(index + closing.len()..);
            }
        } else if opening(rest, tag) {
            depth += 1;
        }
    }
    None
}
