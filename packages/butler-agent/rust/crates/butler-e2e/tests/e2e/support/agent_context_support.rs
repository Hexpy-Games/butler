//! Extract the portion of a context source loaded into a prompt.
#![allow(
    dead_code,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "E2E helpers shared by several test binaries; test assertions"
)]

fn matching_prefix(content: &str, prompt: &str) -> String {
    let content = content.trim();
    if content.is_empty() {
        return String::new();
    }
    let boundaries: Vec<_> = content
        .char_indices()
        .map(|(i, _)| i)
        .chain(std::iter::once(content.len()))
        .collect();
    let (mut low, mut high) = (0, boundaries.len() - 1);
    while low < high {
        let middle = low + (high - low).div_ceil(2);
        if prompt.contains(&content[..boundaries[middle]]) {
            low = middle;
        } else {
            high = middle - 1;
        }
    }
    if boundaries[low] < content.len().min(32) {
        String::new()
    } else {
        content[..boundaries[low]].to_owned()
    }
}

pub(crate) fn loaded_excerpt(id: &str, content: &str, prompt: &str) -> String {
    let needle = format!(
        "[Context excerpt elided; original {} bytes; source {id};",
        content.len()
    );
    if let Some(start) = prompt.find(&needle) {
        let head = &prompt[..start.saturating_sub(1)];
        let Some(end) = prompt[start..].find("]\n").map(|end| start + end + 2) else {
            return String::new();
        };
        let tail = &prompt[end..];
        let boundaries: Vec<_> = content
            .char_indices()
            .map(|(i, _)| i)
            .chain(std::iter::once(content.len()))
            .collect();
        let prefix = boundaries
            .iter()
            .rev()
            .copied()
            .find(|&i| head.ends_with(&content[..i]))
            .unwrap_or(0);
        let suffix = boundaries
            .iter()
            .copied()
            .find(|&i| tail.starts_with(&content[i..]))
            .unwrap_or(content.len());
        return format!(
            "{}\n{}{}",
            &content[..prefix],
            &prompt[start..end],
            &content[suffix..]
        );
    }
    matching_prefix(content, prompt)
}
