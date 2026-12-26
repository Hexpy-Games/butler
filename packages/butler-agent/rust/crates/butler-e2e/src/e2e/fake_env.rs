//! What the fake external CLIs report about the environment they were given.

/// Names (never values) of the variables that could carry Butler's settings or a key.
pub fn sensitive_env_names() -> Vec<String> {
    let mut names: Vec<String> = std::env::vars_os()
        .map(|(name, _)| name.to_string_lossy().into_owned())
        .filter(|name| {
            let upper = name.to_ascii_uppercase();
            ["BUTLER_", "ANTHROPIC_", "CLAUDE", "CCR_"]
                .iter()
                .any(|prefix| upper.starts_with(prefix))
                || upper.contains("API_KEY")
        })
        .collect();
    names.sort();
    names
}
