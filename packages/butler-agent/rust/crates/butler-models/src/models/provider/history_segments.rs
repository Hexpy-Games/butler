//! Byte-preserving history segments. Separators belong to the following segment,
//! so appending a turn does not alter the previous turn's final segment.
use std::ops::Range;

use serde_json::Value;

pub(super) fn items(text: &str, diagnostics: Option<&Value>) -> Option<Vec<Range<usize>>> {
    let diagnostics = Some(diagnostics?);
    let boundary = history_boundary(text, diagnostics)?;
    if text[..boundary].trim().is_empty() {
        return None;
    }
    let (mut output, end) = ranges(text, boundary, diagnostics);
    output.push(end..text.len());
    output.retain(|range| !range.is_empty());
    Some(output)
}

// Guided prompts already identify their authored sections. Use their offsets so
// quoted headings in documents/history/current requests cannot select BP2.
pub(super) fn history_boundary(text: &str, diagnostics: Option<&Value>) -> Option<usize> {
    if let Some(diagnostics) = diagnostics {
        if diagnostics["sourcePromptBytes"].as_u64()? != text.len() as u64 {
            return None;
        }
        let mut offset = 0usize;
        for section in diagnostics["inputSections"].as_array()? {
            if section["id"] == "current-turn-heading" {
                return text
                    .get(offset..)
                    .filter(|tail| tail.starts_with("## Current turn context\n"))
                    .map(|_| offset);
            }
            offset = offset
                .checked_add(usize::try_from(section["bytes"].as_u64()?).ok()?)?
                .checked_add(2)?;
        }
        return None;
    }
    text.find("\n## Current turn context\n")
        .map(|index| index + 1)
}

pub(super) fn ranges(
    text: &str,
    boundary: usize,
    diagnostics: Option<&Value>,
) -> (Vec<Range<usize>>, usize) {
    let Some((start, end)) = history_range(text, boundary, diagnostics) else {
        return (std::iter::once(0..boundary).collect(), boundary);
    };
    let history = &text[start..end];
    let mut offsets = Vec::new();
    let mut offset = start;
    for line in history.split_inclusive('\n') {
        if turn_header(line) {
            offsets.push(if offset == start { offset } else { offset - 1 });
        }
        offset += line.len();
    }
    if offsets.is_empty() {
        return (std::iter::once(0..boundary).collect(), boundary);
    }
    // A bounded window may gain/change a dropped-turn digest. It belongs to
    // history, never the independently cacheable stable documents prefix.
    let mut output = std::iter::once(0..start).collect::<Vec<_>>();
    if offsets[0] > start {
        output.push(start..offsets[0]);
    }
    // Keep every turn append-only; the previous breakpoint is one block back.
    for (index, begin) in offsets.iter().enumerate() {
        let finish = offsets.get(index + 1).copied().unwrap_or(end);
        output.push(*begin..finish);
    }
    (output, end)
}

fn history_range(
    text: &str,
    boundary: usize,
    diagnostics: Option<&Value>,
) -> Option<(usize, usize)> {
    let sections = diagnostics?["inputSections"].as_array()?;
    let mut offset = 0usize;
    for section in sections {
        let bytes = usize::try_from(section["bytes"].as_u64()?).ok()?;
        let end = offset.checked_add(bytes)?;
        if section["id"] == "recent-conversation" {
            return (end <= boundary && text.get(offset..end).is_some()).then_some((offset, end));
        }
        offset = end.checked_add(2)?;
    }
    None
}

fn turn_header(line: &str) -> bool {
    if !line.starts_with("turn ") {
        return false;
    }
    let mut words = line.split_whitespace();
    let header = words.next() == Some("turn")
        && words.next().is_some()
        && words.next() == Some("status")
        && words.next().is_some_and(|status| {
            matches!(
                status,
                "complete" | "failed" | "cancelled" | "interrupted" | "running"
            )
        });
    header
        && match words.next() {
            None => true,
            Some("imported") => words.next().is_none(),
            Some("completed") => {
                words.next().is_some()
                    && match words.next() {
                        None => true,
                        Some("imported") => words.next().is_none(),
                        Some(_) => false,
                    }
            }
            Some(_) => false,
        }
}
