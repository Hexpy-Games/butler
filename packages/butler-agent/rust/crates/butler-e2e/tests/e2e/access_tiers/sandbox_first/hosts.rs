// test-category: security
//! Rows 7–9 and 13: hosts without a sandbox, taint, git and Unix-socket grants.
use super::{Project, args};
use crate::access_tiers::{approve, assert_counts, delivered, paused};
use butler_e2e::e2e::{HarnessError, scenario::Access};
use butler_platform::command_sandbox::{self, WINDOWS_SHELL};
use serde_json::json;

#[tokio::test]
async fn no_sandbox_host_runs_without_a_card_and_keeps_the_lexical_guard()
-> Result<(), HarnessError> {
    butler_e2e::gate!();
    let p = Project::start(
        "SANDBOX-FIRST-NO-SANDBOX",
        Access::Auto,
        &[
            ("BUTLER_TEST_READ_SANDBOX", "unavailable"),
            ("BUTLER_TEST_SECRET_READ_DENIAL", "unavailable"),
            ("BUTLER_TEST_WRITE_SANDBOX", "unavailable"),
        ],
    )
    .await?;
    let key = p.s.sandbox.home.join(".ssh/id_ed25519");
    std::fs::create_dir_all(key.parent().unwrap())?;
    std::fs::write(&key, "ssh-key-marker")?;
    let prompt = "Write the note.";
    p.command(prompt, &args("echo x > made.txt", "mutation"));
    let body = p.no_card(prompt).await?;
    assert_eq!(body["sandbox"], "unisolated", "{body}");
    assert!(p.root.join("made.txt").is_file());
    let prompt = "Read the key.";
    p.command(prompt, &args("cat ~/.ssh/id_ed25519", "read_only"));
    let body = p.no_card(prompt).await?;
    assert_eq!(body["error"]["code"], "protected_path", "{body}");
    assert!(!body.to_string().contains("ssh-key-marker"), "{body}");
    p.finish().await
}

#[tokio::test]
async fn remote_command_after_external_content_asks() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    butler_e2e::skip_unless!(
        command_sandbox::project_write_available(),
        "project-write sandbox"
    );
    let p = Project::start("SANDBOX-FIRST-TAINT", Access::Auto, &[]).await?;
    let outside = p.s.sandbox.home.join("outside.txt");
    std::fs::write(&outside, "outside-note")?;
    let remote = args("echo remote-ok > remote.txt", "remote_observation");
    let prompt = "Check the remote.";
    p.command(prompt, &remote);
    let body = p.no_card(prompt).await?;
    assert_eq!(body["ok"], true, "{body}");
    assert!(p.root.join("remote.txt").is_file());
    // An approved outside read marks the turn External.
    let prompt = "Read the outside note, then check the remote.";
    p.script.rounds.lock().unwrap().insert(
        prompt.into(),
        vec![
            super::call(
                "outside",
                "read_file",
                &json!({"requests":[{"path":outside.to_string_lossy()}]}),
            ),
            super::call("remote", "run_command", &remote),
        ],
    );
    let turn = paused(&p.s, &p.chat, prompt).await?;
    approve(&p.s, &p.chat, "allow", None).await?;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let card = loop {
        let cards = p.s.gw.approval_requests(&p.chat).await?;
        if let Some(card) = cards.into_iter().next() {
            break card;
        }
        assert!(std::time::Instant::now() < deadline, "no card after taint");
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    };
    assert_eq!(card["reason"], "authority.taintReason", "{card}");
    assert_eq!(
        card["approval"]["operation"]["allow_conversation"], false,
        "{card}"
    );
    approve(&p.s, &p.chat, "deny", None).await?;
    delivered(&p.s, &p.chat, &turn).await?;
    assert_counts(&p.s, &turn, 2, 0)?;
    p.finish().await
}

/// Row 9: git works contained, `.git` included (top-level names need the
/// folder-write tier on Linux).
pub(crate) async fn git_contained() -> Result<(), HarnessError> {
    let p = Project::start("SANDBOX-FIRST-GIT", Access::Auto, &[]).await?;
    std::fs::write(p.root.join("a.txt"), "tracked")?;
    let git = "git init && git add -A && git -c user.name=t -c user.email=t@t commit -m x && git config core.autocrlf false";
    let command = if WINDOWS_SHELL {
        format!("cmd /c \"{git}\"")
    } else {
        git.to_owned()
    };
    let prompt = "Commit the project.";
    p.command(prompt, &args(&command, "mutation"));
    let body = p.no_card(prompt).await?;
    assert_eq!(body["ok"], true, "{body}");
    assert_eq!(body["sandbox"], "project_write_contained", "{body}");
    assert!(p.root.join(".git").is_dir(), "the sweep kept .git");
    let log = std::process::Command::new("git")
        .args(["log", "--format=%s"])
        .current_dir(&p.root)
        .output()?;
    assert_eq!(String::from_utf8_lossy(&log.stdout).trim(), "x", "{log:?}");
    p.finish().await
}

#[tokio::test]
async fn git_works_contained() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    butler_e2e::skip_unless!(
        command_sandbox::folder_write_available(),
        "folder-write sandbox (top-level names)"
    );
    git_contained().await
}

#[tokio::test]
async fn granted_folder_opens_its_unix_sockets() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    butler_e2e::skip_unless!(
        command_sandbox::socket_folders_grantable(),
        "write folder grants open Unix sockets (macOS)"
    );
    let p = Project::start("SANDBOX-FIRST-SOCKET", Access::Auto, &[]).await?;
    // sockaddr_un holds about 104 bytes: a short folder outside the home folder.
    let short = uuid::Uuid::new_v4().simple().to_string();
    let folder = std::path::PathBuf::from(format!("/tmp/bs.{}", &short[..8]));
    std::fs::create_dir(&folder)?;
    let socket = folder.join("s.sock");
    let listener = command_sandbox::UnixSocketProbe::bind(&socket)?;
    let connect = format!(
        "python3 -c \"import socket;socket.socket(socket.AF_UNIX).connect('{}')\"",
        socket.display()
    );
    let prompt = "Connect to the agent.";
    p.command(prompt, &args(&connect, "mutation"));
    let body = p.no_card(prompt).await?;
    assert_eq!(body["ok"], false, "{body}");
    assert!(
        body["next_action"]
            .as_str()
            .unwrap_or_default()
            .contains("Unix socket"),
        "{body}"
    );
    let mut granted = args(&connect, "mutation");
    granted["folders"] = json!([{"path":folder,"access":"write"}]);
    let prompt = "Connect to the agent with its folder.";
    p.command(prompt, &granted);
    let turn = paused(&p.s, &p.chat, prompt).await?;
    assert_eq!(p.s.gw.approval_requests(&p.chat).await?.len(), 1);
    approve(&p.s, &p.chat, "allow", Some("conversation")).await?;
    delivered(&p.s, &p.chat, &turn).await?;
    let body = p.result(&turn, prompt).await?;
    assert_eq!(body["ok"], true, "{body}");
    assert!(listener.accept().is_ok());
    granted["command"] = json!(format!("{connect} && echo again"));
    let prompt = "Connect to the agent again.";
    p.command(prompt, &granted);
    let body = p.no_card(prompt).await?;
    assert_eq!(body["ok"], true, "{body}");
    drop(listener);
    std::fs::remove_dir_all(&folder)?;
    p.finish().await
}
