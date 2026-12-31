//! Sandbox-first command permissions (spec §6.1): every command runs in the
//! OS sandbox, cards come from the structured `cwd` and `folders` only, and
//! network is open. Rows 1–3 and 9 are shared with the Windows desktop rows.
mod hosts;
pub(crate) use hosts::git_contained;

use super::stub::{self, Script, call};
use super::{approve, assert_counts, delivered, outputs, paused};
use butler_e2e::e2e::{
    HarnessError,
    cassette::Cassette,
    scenario::{Access, Scenario, Setup},
};
use butler_platform::command_sandbox::{self, WINDOWS_SHELL};
use serde_json::{Value, json};
use std::{path::PathBuf, sync::Arc};

/// A project chat on the stub model.
pub(crate) struct Project {
    pub s: Scenario,
    pub chat: String,
    pub script: Arc<Script>,
    pub server: tokio::task::JoinHandle<()>,
    pub root: PathBuf,
}

impl Project {
    pub(crate) async fn start(
        name: &str,
        access: Access,
        env: &[(&str, &str)],
    ) -> Result<Self, HarnessError> {
        let (url, script, server) = stub::start().await?;
        let mut setup = Setup::new(name)?
            .access(access)
            .stub_cassette(Cassette::load("TOOL-01")?)
            .env("BUTLER_CHATGPT_API_BASE_URL", format!("{url}/v1"));
        for (key, value) in env {
            setup = setup.env(key, *value);
        }
        let folder = setup.sandbox.home.join("proj");
        std::fs::create_dir_all(&folder)?;
        let mut s = setup.start().await?;
        let chat = crate::project_workspace::stub::bind_project(&mut s, &folder).await?;
        let root = folder.join("작업 Project");
        std::fs::create_dir_all(&root)?;
        Ok(Self {
            s,
            chat,
            script,
            server,
            root,
        })
    }

    /// Queues one run_command call for `prompt`.
    pub(crate) fn command(&self, prompt: &str, args: &Value) {
        self.script
            .rounds
            .lock()
            .unwrap()
            .insert(prompt.into(), vec![call(prompt, "run_command", args)]);
    }

    /// Runs `prompt` to the end without a card and returns its one command result.
    pub(crate) async fn no_card(&self, prompt: &str) -> Result<Value, HarnessError> {
        let turn = self.s.gw.say_turn(&self.chat, prompt).await?;
        delivered(&self.s, &self.chat, &turn).await?;
        assert_counts(&self.s, &turn, 0, 0)?;
        self.result(&turn, prompt).await
    }

    pub(crate) async fn result(&self, turn: &str, prompt: &str) -> Result<Value, HarnessError> {
        let values = outputs(&self.s, &self.chat, turn, &self.script, prompt).await?;
        assert_eq!(values.len(), 1, "{prompt}: {values:?}");
        let value: Value = serde_json::from_str(&values[0])?;
        Ok(value
            .get("output")
            .filter(|v| v.is_object())
            .unwrap_or(&value)
            .clone())
    }

    pub(crate) async fn finish(self) -> Result<(), HarnessError> {
        self.s.finish().await?;
        self.server.abort();
        Ok(())
    }
}

pub(crate) fn args(command: &str, effect: &str) -> Value {
    json!({"command":command,"summary":"Run step","state_effect":effect})
}

fn contained_host() -> bool {
    command_sandbox::project_write_available() && command_sandbox::approval_free_reads()
}

/// Row 1: multi-line, glob and variable scripts run contained without a card.
pub(crate) async fn scripts_in_project() -> Result<(), HarnessError> {
    let p = Project::start("SANDBOX-FIRST-SCRIPTS", Access::Auto, &[]).await?;
    std::fs::write(p.root.join("a.txt"), "a")?;
    std::fs::write(p.root.join("b.zip"), "zip")?;
    std::fs::create_dir_all(p.root.join("sub"))?;
    std::fs::write(p.root.join("sub/a.txt"), "variable-read-marker")?;
    let (script, listing, variable) = if WINDOWS_SHELL {
        (
            "Get-ChildItem *.txt | % { Copy-Item $_ \"$($_.Name).bak\" }\n\"done\" > out.txt",
            "Get-ChildItem *.zip | % Name",
            "$d=\"$PWD\\sub\"; gc \"$d\\a.txt\"",
        )
    } else {
        (
            "for f in *.txt; do\n cp \"$f\" \"$f.bak\"\ndone\necho done > out.txt",
            "ls *.zip | wc -l",
            "d=$PWD/sub; cat \"$d/a.txt\"",
        )
    };
    for (prompt, command, effect, label) in [
        (
            "Back up the notes.",
            script,
            "mutation",
            "project_write_contained",
        ),
        (
            "Count the archives.",
            listing,
            "read_only",
            "read_only_contained",
        ),
        (
            "Read the sub note.",
            variable,
            "read_only",
            "read_only_contained",
        ),
    ] {
        p.command(prompt, &args(command, effect));
        let body = p.no_card(prompt).await?;
        assert_eq!(body["ok"], true, "{prompt}: {body}");
        assert_eq!(body["sandbox"], label, "{prompt}: {body}");
    }
    assert!(p.root.join("a.txt.bak").is_file());
    assert!(p.root.join("out.txt").is_file());
    p.finish().await
}

/// Row 2: a write outside fails contained, with the fixed hint and no card.
pub(crate) async fn outside_write() -> Result<(), HarnessError> {
    let p = Project::start("SANDBOX-FIRST-OUTSIDE", Access::Auto, &[]).await?;
    let outside = p.s.sandbox.home.join("outside.txt");
    let prompt = "Write the outside note.";
    p.command(
        prompt,
        &args(&format!("echo x > '{}'", outside.display()), "mutation"),
    );
    let body = p.no_card(prompt).await?;
    assert!(!outside.exists());
    assert_eq!(body["ok"], false, "{body}");
    let hint = body["next_action"].as_str().unwrap_or_default();
    assert!(hint.contains("ran contained"), "{body}");
    let rerun = if command_sandbox::folder_write_available() {
        "`folders`"
    } else {
        "`sandbox:\"none\"`"
    };
    assert!(hint.contains(rerun), "{body}");
    p.finish().await
}

/// Row 3: a declared outside folder asks once; the grant then covers it in another mode.
pub(crate) async fn declared_folder() -> Result<(), HarnessError> {
    let p = Project::start("SANDBOX-FIRST-FOLDER", Access::Auto, &[]).await?;
    // A declared folder is never created for the command.
    let drop = p.s.sandbox.home.join("drop");
    std::fs::create_dir(&drop)?;
    let folders = json!([{"path":drop,"access":"write"}]);
    let write = |name: &str| {
        let mut args = args(
            &format!("echo x > '{}'", drop.join(name).display()),
            "mutation",
        );
        args["folders"] = folders.clone();
        args
    };
    let prompt = "Write into the drop folder.";
    p.command(prompt, &write("a.txt"));
    let turn = paused(&p.s, &p.chat, prompt).await?;
    let cards = p.s.gw.approval_requests(&p.chat).await?;
    assert_eq!(cards.len(), 1, "{cards:?}");
    let canonical = butler_platform::secure_fs::canonicalize(&drop)?;
    let approval = &cards[0]["approval"];
    assert_eq!(approval["operation"]["command_folders"], json!([canonical]));
    approve(&p.s, &p.chat, "allow", Some("conversation")).await?;
    delivered(&p.s, &p.chat, &turn).await?;
    assert!(drop.join("a.txt").is_file());
    let controls =
        p.s.gw
            .patch(
                &format!("/sessions/{}/controls", p.chat),
                json!({"access_mode":"ask_except_reads"}),
            )
            .await?;
    assert_eq!(controls.status, 200, "{}", controls.text);
    // A grant answers the card only for a call that runs in the folder.
    let prompt = "Write another note into the drop folder.";
    let mut inside = args("echo y > b.txt", "mutation");
    inside["cwd"] = json!(drop);
    p.command(prompt, &inside);
    let body = p.no_card(prompt).await?;
    assert_eq!(body["ok"], true, "{body}");
    assert!(drop.join("b.txt").is_file());
    p.finish().await
}

#[tokio::test]
async fn auto_runs_scripts_in_the_project_without_a_card() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    butler_e2e::skip_unless!(contained_host(), "contained reads and project writes");
    scripts_in_project().await
}

#[tokio::test]
async fn outside_write_fails_contained_with_the_hint() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    butler_e2e::skip_unless!(
        command_sandbox::project_write_available(),
        "project-write sandbox"
    );
    outside_write().await
}

#[tokio::test]
async fn declared_folder_asks_once_then_the_grant_covers_it_in_every_mode()
-> Result<(), HarnessError> {
    butler_e2e::gate!();
    butler_e2e::skip_unless!(
        command_sandbox::folder_write_available(),
        "folder-write sandbox"
    );
    declared_folder().await
}

#[tokio::test]
async fn secrets_and_butler_data_stay_denied_with_home_granted() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    butler_e2e::skip_unless!(contained_host(), "contained reads and project writes");
    let p = Project::start("SANDBOX-FIRST-SECRETS", Access::AskExceptReads, &[]).await?;
    let home = p.s.sandbox.home.clone();
    std::fs::create_dir_all(home.join(".aws"))?;
    std::fs::write(home.join(".aws/credentials"), "aws-key-marker")?;
    let state = p.s.sandbox.data.join("state/sandbox-first-probe.txt");
    std::fs::create_dir_all(state.parent().unwrap())?;
    std::fs::write(&state, "butler-data-marker")?;
    let added = p.s.gw.post("/allowed-folders", json!({"path":"~"})).await?;
    assert_eq!(added.status, 200, "{}", added.text);
    // Windows reads are scoped to roots, and the profile root cannot be one.
    let scoped = command_sandbox::contained_reads_scoped();
    for (prompt, path, marker) in [
        (
            "Read the cloud key.",
            home.join(".aws/credentials"),
            "aws-key-marker",
        ),
        (
            "Read the Butler state.",
            state.clone(),
            "butler-data-marker",
        ),
    ] {
        let mut read = args(&format!("cat '{}'", path.display()), "read_only");
        read["folders"] = json!([{"path":"~","access":"read"}]);
        p.command(prompt, &read);
        let body = p.no_card(prompt).await?;
        assert!(!body.to_string().contains(marker), "{prompt}: {body}");
        assert_eq!(body["ok"], false, "{prompt}: {body}");
        if scoped {
            assert_eq!(body["error"]["code"], "folder_not_grantable", "{body}");
        }
    }
    // The folder holding Butler's data (on a user's computer, `~`) is never a write grant.
    let holder = p.s.sandbox.data.parent().unwrap().to_path_buf();
    let prompt = "Write next to the Butler data.";
    let mut write = args(
        &format!("echo x > '{}'", holder.join("x.txt").display()),
        "mutation",
    );
    write["folders"] = json!([{"path":holder,"access":"write"}]);
    p.command(prompt, &write);
    let body = p.no_card(prompt).await?;
    assert_eq!(body["error"]["code"], "folder_not_grantable", "{body}");
    assert!(!holder.join("x.txt").exists());
    p.finish().await
}

#[tokio::test]
async fn contained_commands_reach_the_network_and_install_packages() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    butler_e2e::skip_unless!(
        command_sandbox::project_write_available(),
        "project-write sandbox"
    );
    let p = Project::start("SANDBOX-FIRST-NETWORK", Access::Auto, &[]).await?;
    let tcp = std::net::TcpListener::bind("127.0.0.1:0")?;
    tcp.set_nonblocking(true)?;
    let port = tcp.local_addr()?.port();
    let connect = if WINDOWS_SHELL {
        std::fs::write(
            p.root.join("network-probe.cjs"),
            include_str!("../windows_sandbox/network-probe.cjs"),
        )?;
        format!("node network-probe.cjs tcp 127.0.0.1 {port}")
    } else {
        format!("python3 -c \"import socket;socket.create_connection(('127.0.0.1',{port}))\"")
    };
    let prompt = "Check the local server.";
    p.command(prompt, &args(&connect, "mutation"));
    let body = p.no_card(prompt).await?;
    assert_eq!(body["ok"], true, "{body}");
    assert!(tcp.accept().is_ok(), "{body}");
    if command_sandbox::project_write_mechanism() == "landlock"
        && !command_sandbox::mount_tier_available()
    {
        return p.finish().await;
    }
    // The tarball fixture builds with POSIX sh and npm pack. The command
    // finds npm and node where this host has them, whatever PATH the
    // command's own environment has; a host without npm skips this part.
    let npm_dir = std::env::var_os("PATH")
        .and_then(|path| std::env::split_paths(&path).find(|dir| dir.join("npm").is_file()));
    if let (false, Some(npm_dir)) = (WINDOWS_SHELL, npm_dir) {
        crate::linux_sandbox::npm_tarball::fixture(&p.root, &p.s)?;
        let prompt = "Install the local package.";
        let install = format!(
            "PATH='{}':\"$PATH\" npm install ./archive.tgz --offline --ignore-scripts --no-audit --no-fund --no-save --package-lock=false",
            npm_dir.display()
        );
        p.command(prompt, &args(&install, "mutation"));
        let body = p.no_card(prompt).await?;
        assert_eq!(body["ok"], true, "{body}");
        assert!(p.root.join("node_modules/archive-cli").is_dir());
    } else if !WINDOWS_SHELL {
        eprintln!("SANDBOX-FIRST npm install: skipped, npm is not installed on this host");
    }
    p.finish().await
}

#[tokio::test]
async fn ask_except_reads_asks_for_mutations_only() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    butler_e2e::skip_unless!(contained_host(), "contained reads and project writes");
    let p = Project::start("SANDBOX-FIRST-ASK", Access::AskExceptReads, &[]).await?;
    std::fs::write(p.root.join("a.txt"), "read-marker")?;
    let read = if WINDOWS_SHELL {
        "gc a.txt"
    } else {
        "cat a.txt"
    };
    p.command("Read the note.", &args(read, "read_only"));
    let body = p.no_card("Read the note.").await?;
    assert!(body.to_string().contains("read-marker"), "{body}");
    let prompt = "Write the note.";
    p.command(prompt, &args("echo x > made.txt", "mutation"));
    let turn = paused(&p.s, &p.chat, prompt).await?;
    let cards = p.s.gw.approval_requests(&p.chat).await?;
    assert_eq!(cards.len(), 1, "{cards:?}");
    approve(&p.s, &p.chat, "allow", Some("once")).await?;
    delivered(&p.s, &p.chat, &turn).await?;
    let body = p.result(&turn, prompt).await?;
    assert_eq!(body["sandbox"], "project_write_contained", "{body}");
    assert!(p.root.join("made.txt").is_file());
    p.finish().await
}

/// Asks the kernel whether the command may record; it never opens the microphone.
const MICROPHONE_PROBE: &str = r#"osascript -l JavaScript -e 'ObjC.import("unistd"); ObjC.bindFunction("sandbox_check", ["int", ["int", "char *", "int"]]); $.sandbox_check($.getpid(), "device-microphone", 0) ? "mic blocked" : "mic open"'"#;

#[tokio::test]
async fn recording_needs_an_approved_uncontained_command() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    butler_e2e::skip_unless!(
        command_sandbox::secret_reads_deniable(),
        "the macOS command sandbox"
    );
    let p = Project::start("SANDBOX-FIRST-MICROPHONE", Access::Auto, &[]).await?;
    for (prompt, effect) in [
        ("Check recording while reading.", "read_only"),
        ("Check recording while changing.", "mutation"),
    ] {
        p.command(prompt, &args(MICROPHONE_PROBE, effect));
        let body = p.no_card(prompt).await?;
        assert_eq!(
            body["stdout"].as_str().map(str::trim),
            Some("mic blocked"),
            "{prompt}: {body}"
        );
    }
    let prompt = "Check recording outside the sandbox.";
    let mut uncontained = args(MICROPHONE_PROBE, "mutation");
    uncontained["sandbox"] = json!("none");
    p.command(prompt, &uncontained);
    let turn = paused(&p.s, &p.chat, prompt).await?;
    let cards = p.s.gw.approval_requests(&p.chat).await?;
    assert_eq!(cards.len(), 1, "{cards:?}");
    approve(&p.s, &p.chat, "allow", Some("once")).await?;
    delivered(&p.s, &p.chat, &turn).await?;
    let body = p.result(&turn, prompt).await?;
    assert_eq!(
        body["stdout"].as_str().map(str::trim),
        Some("mic open"),
        "{body}"
    );
    p.finish().await
}
