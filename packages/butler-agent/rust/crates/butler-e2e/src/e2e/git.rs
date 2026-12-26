//! Git repositories and scratch projects for scenarios that run Git.
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test assertions")]

use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::json;

use super::HarnessError;
use super::scenario::Scenario;

/// Runs `git` in `folder` with a fixed identity; panics on failure.
pub fn git(folder: &Path, args: &[&str]) {
    let output = Command::new("git")
        .arg("-C")
        .arg(folder)
        .args([
            "-c",
            "user.name=Butler E2E",
            "-c",
            "user.email=e2e@example.invalid",
            "-c",
            "init.defaultBranch=main",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .output()
        .expect("git runs");
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// Creates a scratch project; its id and folder.
pub async fn project(s: &Scenario, name: &str) -> Result<(String, PathBuf), HarnessError> {
    let created =
        s.gw.post(
            "/projects",
            json!({"source": "scratch", "display_name": name}),
        )
        .await?;
    assert_eq!(created.status, 201, "{}", created.text);
    let id = created.data()["project"]["id"].as_str().unwrap().to_owned();
    let folder = s.sandbox.home.join("butler-workspace").join(name);
    assert!(folder.is_dir(), "no project folder at {}", folder.display());
    Ok((id, folder))
}

/// Initializes a repository with one commit of `tracked.txt` on `main`.
pub fn init_repository(folder: &Path) -> Result<(), HarnessError> {
    git(folder, &["init", "-q"]);
    std::fs::write(folder.join("tracked.txt"), "first\n")?;
    git(folder, &["add", "tracked.txt"]);
    git(folder, &["commit", "-q", "-m", "first"]);
    Ok(())
}

/// Writes a shell script: `lines`, one per line. Where files run by their
/// execute bit it is marked executable; Git for Windows runs it with its own
/// `sh`.
pub fn script(path: &Path, lines: &[&str]) -> Result<(), HarnessError> {
    super::executable::write_script(path, &format!("#!/bin/sh\n{}\n", lines.join("\n")))?;
    Ok(())
}

/// `path` with forward slashes: what Git's shell and config both take.
pub fn slash(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

/// Proves a hook script can run at all here, so that "it did not run" in the
/// scenario means the product refused it: Git runs it with `args`, then the
/// marker it leaves is removed.
pub fn assert_hook_can_run(folder: &Path, args: &[&str], marker: &Path) {
    git(folder, args);
    assert!(marker.exists(), "the hook cannot run in this environment");
    std::fs::remove_file(marker).unwrap();
}
