//! INS-18 — what the installer refuses in a zip archive, on every host.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test assertions"
)]

use super::install_support;

use std::fs;

use butler_e2e::e2e::HarnessError;
use butler_e2e::e2e::install_fixture::{RawEntry, hostile_zip};
use install_support::{assert_nothing_installed, error_code, run, sandbox};
use tar::EntryType;

fn file(name: &str) -> RawEntry<'_> {
    RawEntry {
        name,
        kind: EntryType::Regular,
        link: None,
        data: b"x",
    }
}

/// INS-18 — a zip entry that names a place outside the install, or that is a
/// symbolic link, installs nothing; a plain zip still needs a manifest.
#[test]
fn ins_18_hostile_zip_entries_install_nothing() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (mut sandbox, launch) = sandbox("INS-18")?;
    let archives = sandbox.root.join("archives");
    fs::create_dir_all(&archives)?;
    let home = sandbox.root.join("agent-home");
    let link = RawEntry {
        name: "l",
        kind: EntryType::Symlink,
        link: Some("../../outside"),
        data: b"",
    };
    let cases = [
        ("dotdot", file("../escape.txt"), "install_archive_unsafe"),
        ("absolute", file("/escape.txt"), "install_archive_unsafe"),
        (
            "backslash",
            file("resources\\x.txt"),
            "install_archive_unsafe",
        ),
        ("stream", file("file.txt:stream"), "install_archive_unsafe"),
        ("device", file("resources/NUL"), "install_archive_unsafe"),
        ("link", link, "install_archive_unsafe"),
        (
            "no-manifest",
            file("butler-agent"),
            "install_manifest_invalid",
        ),
    ];
    for (name, entry, expected) in &cases {
        let path = archives.join(format!("{name}.zip"));
        hostile_zip(&path, std::slice::from_ref(entry))?;
        let output = run(launch.command().args([
            "install",
            "--from",
            &path.display().to_string(),
            "--json",
        ]))?;
        assert_eq!(&error_code(&output)?, expected, "{name}: {}", output.stdout);
        assert_nothing_installed(&home, name);
        assert!(
            !sandbox.root.join("escape.txt").exists(),
            "{name}: escaped the home"
        );
        assert!(
            !home.join("escape.txt").exists(),
            "{name}: escaped the staging dir"
        );
    }
    sandbox.mark_success();
    Ok(())
}
