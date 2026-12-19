use serde_json::{Value, json};

use super::super::history_segments;

pub(super) fn blocks(
    text: &str,
    boundary: usize,
    diagnostics: Option<&Value>,
) -> (Vec<Value>, usize) {
    let (ranges, end) = history_segments::ranges(text, boundary, diagnostics);
    let blocks = ranges
        .into_iter()
        .map(|range| json!({"type":"text","text":&text[range]}))
        .collect();
    (blocks, end)
}

#[cfg(test)]
pub(super) mod tests;
