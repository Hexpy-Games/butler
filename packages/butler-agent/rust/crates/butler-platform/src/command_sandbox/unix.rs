//! POSIX shells.

use std::collections::HashMap;

use super::Invocation;

pub(super) const ESCAPE: char = '\\';

pub(super) const POSIX: bool = true;

const KEPT_PATH: &str = "BUTLER_KEPT_PATH";

pub(super) fn working_directory(path: &std::path::Path) -> std::io::Result<std::path::PathBuf> {
    Ok(path.to_path_buf())
}

pub(super) fn member_access_dot(_ch: char, _previous: Option<char>, _quoted: bool) -> bool {
    false
}

pub(super) fn path_script(command: &str) -> &str {
    command
}

pub(super) fn add_arguments(command: &mut std::process::Command, invocation: &Invocation) {
    command.args(&invocation.arguments);
}

pub(super) fn keep_path_first(environment: &mut HashMap<String, String>, path: &str) {
    environment.insert(KEPT_PATH.to_owned(), path.to_owned());
}

fn script(command: &str, kept: bool) -> String {
    if kept {
        format!(
            "PATH=\"${KEPT_PATH}${{PATH:+:$PATH}}\"; export PATH; unset {KEPT_PATH}\n{command}"
        )
    } else {
        command.to_owned()
    }
}

pub(super) fn login_shell(command: &str, environment: &HashMap<String, String>) -> Invocation {
    Invocation {
        program: "/bin/sh".into(),
        arguments: vec![
            "-lc".into(),
            script(command, environment.contains_key(KEPT_PATH)),
        ],
        ..Default::default()
    }
}

pub(super) fn hook_shell(command: &str, environment: &HashMap<String, String>) -> Invocation {
    login_shell(command, environment)
}

pub(super) fn legacy_shell(
    command: &str,
    pipefail: bool,
    environment: &HashMap<String, Option<String>>,
) -> Invocation {
    let mut arguments = if pipefail {
        vec!["-o".into(), "pipefail".into()]
    } else {
        Vec::new()
    };
    arguments.extend([
        "-lc".into(),
        script(
            command,
            environment.get(KEPT_PATH).is_some_and(Option::is_some),
        ),
    ]);
    Invocation {
        program: "/bin/bash".into(),
        arguments,
        ..Default::default()
    }
}

pub(super) fn is_registry_path(_path: &str) -> bool {
    false
}

pub(super) fn normalize_path_token(path: &str) -> String {
    crate::tool_paths::expand_home(path, crate::user_dirs::home_dir().as_deref())
        .unwrap_or_else(|_| path.to_owned())
}
