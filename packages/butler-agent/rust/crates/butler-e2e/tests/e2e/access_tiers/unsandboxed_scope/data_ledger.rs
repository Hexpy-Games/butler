// test-category: security
use super::super::stub::{self, Script};
use super::super::{approve, assert_counts, delivered, outputs, paused};
use super::{command_body, setup, shell_written_text, submit_args};
use butler_e2e::e2e::{
    HarnessError,
    cassette::Cassette,
    scenario::{Access, Scenario, Setup},
};
use butler_platform::command_sandbox::POSIX_SHELL;
use butler_platform::secure_fs::canonicalize;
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
    let (s, chat, script, server) = setup(access, access == Access::AskExceptReads).await?;
    let data = &s.sandbox.data;
    let home = &s.sandbox.home;
    let ledger = data.join("project-ledger").join("projects");
    let record = ledger.join("p").join("record.json");
    std::fs::create_dir_all(record.parent().unwrap())?;
    std::fs::write(&record, RECORD)?;
    butler_platform::secure_fs::fixture_links::directory_alias(&ledger, &home.join("ledger-link"))?;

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

#[tokio::test]
async fn uncontained_project_command_grant_stays_in_the_conversation() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (url, script, server) = stub::start().await?;
    let s = Setup::new("UNCONTAINED-PROJECT-GRANT")?
        .access(Access::AskExceptReads)
        .stub_cassette(Cassette::load("TOOL-01")?)
        .env("BUTLER_CHATGPT_API_BASE_URL", format!("{url}/v1"))
        .start()
        .await?;
    let project = canonicalize(s.sandbox.data.parent().unwrap())?;
    let token = crate::project_workspace::stub::selection(&s, &project)?;
    let reply =
        s.gw.post(
            "/projects",
            json!({"source":"existing_folder",
        "display_name":"Uncontained project","folder_selection_token":token}),
        )
        .await?;
    assert_eq!(reply.status, 201, "{}", reply.text);
    let created = reply.data();
    let project_id = &created["project"]["id"];
    let mut chats = Vec::new();
    for title in ["First conversation", "Second conversation"] {
        let reply =
            s.gw.post(
                "/sessions",
                json!({"kind":"project","project_id":project_id,
            "workspace_mode":"local","title":title}),
            )
            .await?;
        assert_eq!(reply.status, 201, "{}", reply.text);
        chats.push(reply.data()["session"]["id"].as_str().unwrap().to_owned());
    }
    for (prompt, command) in [
        ("First command", "echo first"),
        ("Second command", "echo second"),
        ("Command in new chat", "echo first"),
    ] {
        let args = json!({"command":command,"cwd":".","state_effect":"mutation","summary":"Run"});
        script.rounds.lock().unwrap().insert(
            prompt.into(),
            vec![stub::call(prompt, "run_command", &args)],
        );
    }
    let chat = &chats[0];
    let turn = paused(&s, chat, "First command").await?;
    let cards = s.gw.approval_requests(chat).await?;
    assert_eq!(cards.len(), 1);
    assert_eq!(
        cards[0]["approval"]["operation"]["command_folders"],
        json!([project])
    );
    approve(&s, chat, "allow", Some("conversation")).await?;
    delivered(&s, chat, &turn).await?;

    let turn = s.gw.say_turn(chat, "Second command").await?;
    delivered(&s, chat, &turn).await?;
    assert_counts(&s, &turn, 0, 0)?;
    let output = outputs(&s, chat, &turn, &script, "Second command").await?;
    let value: Value = serde_json::from_str(&output[0])?;
    assert_eq!(
        command_body(&value)["stdout"].as_str().unwrap().trim(),
        "second"
    );

    let chat = &chats[1];
    let turn = paused(&s, chat, "Command in new chat").await?;
    approve(&s, chat, "deny", None).await?;
    delivered(&s, chat, &turn).await?;
    s.finish().await?;
    server.abort();
    Ok(())
}
