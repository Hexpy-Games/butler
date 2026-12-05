// test-category: security
use super::super::stub::Script;
use super::super::{approve, delivered, outputs};
use super::{REASON, command_body, setup, shell_written_text, submit_args};
use butler_e2e::e2e::{
    HarnessError,
    scenario::{Access, Scenario},
};
use butler_platform::command_sandbox::POSIX_SHELL;
use serde_json::{Value, json};
use std::path::Path;

const RECORD: &str = "ledger-record-marker";

fn writes(data: &Path, home: &Path) -> Vec<(&'static str, String)> {
    let record = data
        .join("project-ledger")
        .join("projects")
        .join("p")
        .join("record.json");
    let record = record.display();
    let link = home.join("ledger-link").join("p").join("record.json");
    let env = if POSIX_SHELL {
        r#"echo changed > "$BUTLER_DATA/project-ledger/projects/p/record.json""#
    } else {
        r#"echo changed > "$env:BUTLER_DATA\project-ledger\projects\p\record.json""#
    };
    let mut commands = vec![
        ("literal", format!("echo changed > '{record}'")),
        ("symlink", format!("echo changed > '{}'", link.display())),
        ("env", env.into()),
        ("bare", format!("pwd > '{record}'")),
    ];
    if !POSIX_SHELL {
        let uppercase = record.to_string().to_uppercase();
        commands.push(("case", format!("echo changed > '{uppercase}'")));
        commands.push((
            "cmdlet",
            format!("Set-Content -Path '{record}' -Value changed"),
        ));
    }
    commands
}

async fn run(
    s: &Scenario,
    chat: &str,
    script: &std::sync::Arc<Script>,
    name: &str,
    command: &str,
    effect: &str,
    unsandboxed: bool,
) -> Result<Value, HarnessError> {
    let mut args = json!({"command":command,"cwd":".","summary":"Run step","state_effect":effect});
    if unsandboxed {
        args["sandbox"] = json!("none");
    }
    let (turn, state) = submit_args(s, chat, script, name, args).await?;
    if unsandboxed {
        assert_eq!(state["state"], "waiting_for_form", "{name}: {state}");
        let cards = s.gw.approval_requests(chat).await?;
        assert_eq!(cards.len(), 1, "{name}: {cards:?}");
        assert_eq!(cards[0]["reason"], REASON, "{name}: {cards:?}");
    }
    if state["state"] == "waiting_for_form" {
        approve(s, chat, "allow", None).await?;
    }
    delivered(s, chat, &turn).await?;
    let values = outputs(s, chat, &turn, script, name).await?;
    assert_eq!(values.len(), 1, "{name}: {values:?}");
    let parsed = serde_json::from_str(&values[0])?;
    Ok(command_body(&parsed).clone())
}

async fn data_ledger(access: Access) -> Result<(), HarnessError> {
    let (s, chat, script, server) = setup(access).await?;
    let data = &s.sandbox.data;
    let home = &s.sandbox.home;
    let ledger = data.join("project-ledger").join("projects");
    let record = ledger.join("p").join("record.json");
    std::fs::create_dir_all(record.parent().unwrap())?;
    std::fs::write(&record, RECORD)?;
    butler_platform::secure_fs::symlink(&ledger, &home.join("ledger-link"))?;

    for (name, command) in writes(data, home) {
        let body = run(
            &s,
            &chat,
            &script,
            name,
            &command,
            "mutation",
            access == Access::AskExceptReads,
        )
        .await?;
        assert_eq!(body["ok"], false, "{name}: {body}");
        assert_eq!(body["error"]["code"], "protected_path", "{name}: {body}");
        let next = body["error"]["next_action"].as_str().unwrap_or_default();
        assert!(next.contains("project_ledger_update"), "{name}: {body}");
        assert!(
            next.contains("project-ledger record update"),
            "{name}: {body}"
        );
        assert!(body.get("exit_code").is_none(), "{name}: {body}");
        assert_eq!(std::fs::read_to_string(&record)?, RECORD, "{name}");
    }

    let read = format!("cat '{}'", record.display());
    let body = run(&s, &chat, &script, "read", &read, "read_only", false).await?;
    assert_eq!(body["exit_code"], 0, "read: {body}");
    assert!(
        body["stdout"].as_str().unwrap_or_default().contains(RECORD),
        "read: {body}"
    );
    assert!(body.get("error").is_none(), "read: {body}");

    let read_out = format!("{read} > ledger-copy.txt");
    let body = run(&s, &chat, &script, "read-out", &read_out, "mutation", false).await?;
    assert_eq!(body["exit_code"], 0, "read-out: {body}");
    assert!(body.get("error").is_none(), "read-out: {body}");
    assert_eq!(
        shell_written_text(&home.join("proj/작업 Project/ledger-copy.txt"))?.trim(),
        RECORD
    );
    s.finish().await?;
    server.abort();
    Ok(())
}

#[tokio::test]
async fn data_ledger_writes_are_refused_after_unsandboxed_approval() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    data_ledger(Access::AskExceptReads).await
}

#[tokio::test]
async fn data_ledger_writes_are_refused_under_full_access() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    data_ledger(Access::FullAccess).await
}
