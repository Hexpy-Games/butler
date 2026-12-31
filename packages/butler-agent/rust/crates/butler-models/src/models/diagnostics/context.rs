pub(super) fn is_context_limit(value: &str) -> bool {
    let value = value.to_ascii_lowercase();
    [
        "context length",
        "context size",
        "context window",
        "maximum context",
        "too many tokens",
        "token limit",
        "prompt is too long",
    ]
    .iter()
    .any(|term| value.contains(term))
}
