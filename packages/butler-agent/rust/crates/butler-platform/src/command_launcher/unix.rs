//! A POSIX shell script.

use std::path::{Path, PathBuf};

use super::{Ownership, Target};
use std::{fs, io};

pub use super::{ownership as data_ownership, remove_if_ours as remove_data};

pub(super) const FILE_NAME: &str = "butler";
pub(super) const DATA_FILE_NAME: &str = FILE_NAME;
pub(super) const HAS_PRE_NATIVE_LAUNCHER: bool = true;
/// The second line of every launcher this host writes.
pub(super) const MARKER_LINE: &str = "# butler-native-launcher v1";

pub(super) fn render(target: &Target<'_>) -> String {
    let data = target.data_default.map_or_else(String::new, |data| {
        format!(
            "BUTLER_DATA=\"${{BUTLER_DATA:-{}}}\"\nexport BUTLER_DATA\n",
            double_quoted(data)
        )
    });
    format!(
        "#!/bin/sh\n{MARKER_LINE}\n# Managed by Butler: rewritten by the installer.\n\
         {data}exec {program} --installation-root {root} --resource-root {resources} \"$@\"\n",
        program = single_quoted(target.program),
        root = single_quoted(target.installation_root),
        resources = single_quoted(target.resource_root),
    )
}

/// The program of the `exec '<program>' ...` line.
pub(super) fn program(contents: &str) -> Option<PathBuf> {
    let line = contents
        .lines()
        .find_map(|line| line.strip_prefix("exec '"))?;
    let mut program = String::new();
    let mut rest = line;
    loop {
        let end = rest.find('\'')?;
        program.push_str(rest.get(..end)?);
        rest = rest.get(end + 1..)?;
        // `'\''` is an escaped quote inside a quoted word.
        match rest.strip_prefix("\\''") {
            Some(after) => {
                program.push('\'');
                rest = after;
            }
            None => return Some(PathBuf::from(program)),
        }
    }
}

fn single_quoted(path: &Path) -> String {
    format!("'{}'", path.to_string_lossy().replace('\'', "'\\''"))
}

/// Escapes a path for use inside `"..."` in a POSIX shell.
fn double_quoted(path: &Path) -> String {
    let mut out = String::new();
    for character in path.to_string_lossy().chars() {
        if matches!(character, '"' | '\\' | '$' | '`') {
            out.push('\\');
        }
        out.push(character);
    }
    out
}

/// Whether the data-folder launcher already runs the selected target.
pub fn data_is_current(path: &Path, target: &Target<'_>) -> bool {
    super::is_current(path, &render(target))
}

/// Writes the data-folder launcher after its ownership has been checked.
pub fn write_data(path: &Path, target: &Target<'_>, owned: Option<Ownership>) -> io::Result<()> {
    if owned == Some(Ownership::Stale) {
        super::keep_previous(path)?;
    }
    super::write(path, &render(target))
}

/// The program named by the data-folder launcher.
pub fn data_program(path: &Path) -> Option<PathBuf> {
    program(&fs::read_to_string(path).ok()?)
}
