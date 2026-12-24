//! A standalone `.cmd` batch file or a data-folder executable binding.

use std::path::{Path, PathBuf};
use std::{fs, io};

use super::{Ownership, Removal, Target};
use crate::launcher::AGENT_BINARY;

pub(super) const FILE_NAME: &str = "butler.cmd";
pub(super) const DATA_FILE_NAME: &str = "butler.exe";
pub(super) const HAS_PRE_NATIVE_LAUNCHER: bool = false;
/// The second line of every launcher this host writes.
pub(super) const MARKER_LINE: &str = "REM butler-native-launcher v1";

pub(super) fn render(target: &Target<'_>) -> String {
    let data = target.data_default.map_or_else(String::new, |data| {
        format!(
            "if not defined BUTLER_DATA set \"BUTLER_DATA={}\"\r\n",
            data.display()
        )
    });
    format!(
        "@echo off\r\n{MARKER_LINE}\r\nREM Managed by Butler: rewritten by the installer.\r\n\
         {data}\"{program}\" --installation-root \"{root}\" --resource-root \"{resources}\" %*\r\n",
        program = target.program.display(),
        root = target.installation_root.display(),
        resources = target.resource_root.display(),
    )
}

/// The program of the launcher's last line: its first quoted word.
pub(super) fn program(contents: &str) -> Option<PathBuf> {
    let line = contents.lines().find_map(|line| line.strip_prefix('"'))?;
    Some(PathBuf::from(line.get(..line.find('"')?)?))
}

/// The absolute program named by the executable binding, even if it was removed.
pub fn data_program(path: &Path) -> Option<PathBuf> {
    if !path.is_file() {
        return program(&fs::read_to_string(path.with_file_name(FILE_NAME)).ok()?);
    }
    binding_target(path)
}

fn binding_target(path: &Path) -> Option<PathBuf> {
    let marker = path.with_extension("exe.target");
    let metadata = fs::symlink_metadata(&marker).ok()?;
    if !metadata.file_type().is_file() || metadata.len() > 32768 {
        return None;
    }
    let text = fs::read_to_string(marker).ok()?;
    let target = PathBuf::from(&text);
    (target.is_absolute()
        && !text.contains(['\r', '\n'])
        && target.file_name().is_some_and(|name| name == AGENT_BINARY))
    .then_some(target)
}

/// Ownership of the data-folder binding or its legacy batch file.
pub fn data_ownership(path: &Path) -> io::Result<Option<Ownership>> {
    let bound = binding_target(path).is_some();
    match fs::symlink_metadata(path) {
        Ok(metadata) if bound && metadata.file_type().is_file() => {
            return Ok(Some(Ownership::Ours));
        }
        Ok(_) => return Ok(Some(Ownership::Foreign)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    match fs::symlink_metadata(path.with_extension("exe.target")) {
        Ok(_) if !bound => return Ok(Some(Ownership::Foreign)),
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    super::ownership(&path.with_file_name(FILE_NAME))
}

/// Whether the binding names and links to the selected target.
pub fn data_is_current(path: &Path, target: &Target<'_>) -> bool {
    path.is_file()
        && binding_target(path).as_deref() == Some(target.program)
        && same_file::is_same_file(path, target.program).unwrap_or(false)
}

/// Publishes a new hardlink and binding after ownership has been checked.
pub fn write_data(path: &Path, target: &Target<'_>, _owned: Option<Ownership>) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let marker = path.with_extension("exe.target");
    let mut old = path.with_extension("exe.old");
    let replacing = path.is_file();
    if replacing {
        match fs::remove_file(&old) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(_) => {
                let pid = std::process::id();
                for n in 0_u64.. {
                    old = path.with_extension(format!("exe.old-{pid}-{n}"));
                    match fs::symlink_metadata(&old) {
                        Ok(_) => {}
                        Err(error) if error.kind() == io::ErrorKind::NotFound => break,
                        Err(error) => return Err(error),
                    }
                }
            }
        }
        fs::rename(path, &old)?;
    }
    let result = fs::hard_link(target.program, path).and_then(|()| {
        let result = super::write(&marker, &target.program.to_string_lossy());
        if result.is_err() {
            let _ = fs::remove_file(path);
        }
        result
    });
    if let Err(error) = result {
        if replacing {
            fs::rename(&old, path)?;
        }
        // A cross-volume hardlink also stops here. The caller logs the OS error.
        return Err(error);
    }
    if let Some(parent) = path.parent()
        && let Ok(entries) = fs::read_dir(parent)
    {
        for entry in entries.flatten() {
            if entry
                .file_name()
                .to_string_lossy()
                .starts_with("butler.exe.old")
            {
                let _ = fs::remove_file(entry.path());
            }
        }
    }
    super::remove_if_ours(&path.with_file_name(FILE_NAME))?;
    Ok(())
}

/// Removes the executable and marker if the data-folder binding is ours. The
/// running program keeps one link as `butler.exe.old`, because Windows cannot
/// delete the last link of a running image; a later `butler install` that
/// writes the command deletes it.
pub fn remove_data(path: &Path) -> io::Result<Removal> {
    match data_ownership(path)? {
        None => Ok(Removal::Absent),
        Some(Ownership::Ours) if path.is_file() => {
            let running = std::env::current_exe()
                .and_then(|program| same_file::is_same_file(path, program))
                .unwrap_or(false);
            if running {
                fs::rename(path, path.with_extension("exe.old"))?;
                fs::remove_file(path.with_extension("exe.target"))?;
            } else {
                fs::remove_file(path)?;
                fs::remove_file(path.with_extension("exe.target"))?;
                let _ = fs::remove_file(path.with_extension("exe.old"));
            }
            super::remove_if_ours(&path.with_file_name(FILE_NAME))?;
            Ok(Removal::Removed)
        }
        Some(Ownership::Ours) => super::remove_if_ours(&path.with_file_name(FILE_NAME)),
        Some(Ownership::Stale | Ownership::Foreign) => Ok(Removal::Kept),
    }
}
