use super::stub::{self, call};
use super::{approve, assert_counts, delivered, outputs, paused, read};
use butler_e2e::e2e::{
    HarnessError,
    cassette::Cassette,
    scenario::{Access, Setup},
};
use butler_platform::{command_sandbox::WINDOWS_SHELL, secure_fs::canonicalize};
use rusqlite::Connection;
use serde_json::json;
use std::path::Path;

#[tokio::test]
async fn reusable_read_folder_grants() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (url, script, server) = stub::start().await?;
    let setup = Setup::new("READ-FOLDER-GRANTS")?
        .access(Access::Auto)
        .stub_cassette(Cassette::load("TOOL-01")?)
        .env("BUTLER_CHATGPT_API_BASE_URL", format!("{url}/v1"));
    let home = &setup.sandbox.home;
    let project = home.join("project");
    let downloads = home.join("Downloads");
    let other = home.join("Other");
    for folder in [&project, &downloads, &other] {
        std::fs::create_dir_all(folder)?;
    }
    for (path, marker) in [
        (downloads.join("a.txt"), "a-marker"),
        (downloads.join("b.txt"), "b-marker"),
        (downloads.join("c.txt"), "c-marker"),
        (downloads.join(".env"), "env-marker"),
        (other.join("d.txt"), "d-marker"),
        (other.join("e.txt"), "e-marker"),
    ] {
        std::fs::write(path, marker)?;
    }

    let mut s = setup.start().await?;
    let added =
        s.gw.post("/allowed-folders", json!({"path":project}))
            .await?;
    assert_eq!(added.status, 200, "{}", added.text);
    s.agent.terminate().await?;
    let db = Connection::open(s.sandbox.data.join("agent-runtime/btcc.sqlite"))?;
    // The released v0.1.7 table, before per-kind folder rules existed.
    let old = "CREATE TABLE btcc_permission_rules (
  rule_id TEXT PRIMARY KEY,
  effect TEXT NOT NULL CHECK (effect IN ('allow','deny')),
  kind TEXT NOT NULL CHECK (kind IN ('command_prefix','folder')),
  pattern TEXT NOT NULL,
  owner_session_id TEXT,
  created_at TEXT NOT NULL, revoked_at TEXT,
  CHECK (kind = 'command_prefix' OR (effect = 'allow' AND owner_session_id IS NULL))
);";
    assert!(!old.contains("read_folder"));
    db.execute_batch("BEGIN; ALTER TABLE btcc_permission_rules RENAME TO old_permission_rules;")?;
    db.execute_batch(old)?;
    db.execute_batch(
        "INSERT INTO btcc_permission_rules SELECT * FROM old_permission_rules;
         DROP TABLE old_permission_rules;
         CREATE UNIQUE INDEX idx_btcc_permission_rules_active
         ON btcc_permission_rules(effect, kind, pattern, IFNULL(owner_session_id,'')) WHERE revoked_at IS NULL;
         CREATE INDEX idx_btcc_permission_rules_owner
         ON btcc_permission_rules(owner_session_id, revoked_at);
         COMMIT;",
    )?;
    drop(db);
    s.gw = s.agent.start_again().await?;
    let listed = s.gw.get("/allowed-folders").await?;
    assert_eq!(listed.status, 200, "{}", listed.text);
    assert_eq!(
        listed.data()["folders"][0]["path"],
        json!(canonicalize(&project)?)
    );

    let chat = crate::project_workspace::stub::bind_project(&mut s, &project).await?;
    // The command declares the folder it reads; only hosts whose contained
    // reads are scoped to roots (Windows) ask for it.
    let command = |id: &str, path: &Path| {
        let file = path.to_string_lossy();
        let command = if WINDOWS_SHELL {
            format!("Get-Content -LiteralPath '{file}'")
        } else {
            format!("cat '{file}'")
        };
        call(
            id,
            "run_command",
            &json!({"command":command,"cwd":".","state_effect":"read_only","summary":"Read file",
                "folders":[{"path":path.parent().unwrap(),"access":"read"}]}),
        )
    };
    let scoped = butler_platform::command_sandbox::contained_reads_scoped();
    let new_file = downloads.join("new.txt");
    script.rounds.lock().unwrap().extend([
        (
            "Read a.".into(),
            vec![read("a", &downloads.join("a.txt").to_string_lossy())],
        ),
        (
            "Read b.".into(),
            vec![read("b", &downloads.join("b.txt").to_string_lossy())],
        ),
        (
            "Read c.".into(),
            vec![command("c", &downloads.join("c.txt"))],
        ),
        (
            "Write a file.".into(),
            vec![call(
                "write",
                "write_file",
                &json!({"path":new_file,"content":"new"}),
            )],
        ),
        (
            "Read the env file.".into(),
            vec![read("env", &downloads.join(".env").to_string_lossy())],
        ),
        ("Read d.".into(), vec![command("d", &other.join("d.txt"))]),
        (
            "Read e.".into(),
            vec![read("e", &other.join("e.txt").to_string_lossy())],
        ),
    ]);

    let id = paused(&s, &chat, "Read a.").await?;
    let cards = s.gw.approval_requests(&chat).await?;
    let operation = &cards[0]["approval"]["operation"];
    assert_eq!(
        operation["read_folders"],
        json!([canonicalize(&downloads)?])
    );
    assert_ne!(operation["allow_conversation"], false);
    approve(&s, &chat, "allow", Some("always")).await?;
    delivered(&s, &chat, &id).await?;
    assert_counts(&s, &id, 1, 0)?;

    for (prompt, marker) in [("Read b.", "b-marker"), ("Read c.", "c-marker")] {
        let id = s.gw.say_turn(&chat, prompt).await?;
        delivered(&s, &chat, &id).await?;
        assert_counts(&s, &id, 0, 0)?;
        let output = outputs(&s, &chat, &id, &script, prompt).await?;
        assert!(
            output.iter().any(|value| value.contains(marker)),
            "{output:?}"
        );
    }

    let id = paused(&s, &chat, "Write a file.").await?;
    approve(&s, &chat, "deny", None).await?;
    delivered(&s, &chat, &id).await?;
    assert!(!new_file.exists());

    let prompt = "Read the env file.";
    let id = paused(&s, &chat, prompt).await?;
    approve(&s, &chat, "deny", None).await?;
    delivered(&s, &chat, &id).await?;
    let output = outputs(&s, &chat, &id, &script, prompt).await?;
    assert!(
        output.iter().all(|value| !value.contains("env-marker")),
        "{output:?}"
    );

    let prompt = "Read e.";
    if scoped {
        let id = paused(&s, &chat, "Read d.").await?;
        approve(&s, &chat, "allow", Some("conversation")).await?;
        delivered(&s, &chat, &id).await?;
    } else {
        // A plain read runs without a card, so no grant is offered; the file
        // read then asks and its card saves the conversation grant.
        let id = s.gw.say_turn(&chat, "Read d.").await?;
        delivered(&s, &chat, &id).await?;
        assert_counts(&s, &id, 0, 0)?;
        let id = paused(&s, &chat, prompt).await?;
        approve(&s, &chat, "allow", Some("conversation")).await?;
        delivered(&s, &chat, &id).await?;
    }
    let prompt = if scoped { prompt } else { "Read e again." };
    script.rounds.lock().unwrap().insert(
        prompt.into(),
        vec![read("e", &other.join("e.txt").to_string_lossy())],
    );
    let id = s.gw.say_turn(&chat, prompt).await?;
    delivered(&s, &chat, &id).await?;
    assert_counts(&s, &id, 0, 0)?;
    let output = outputs(&s, &chat, &id, &script, prompt).await?;
    assert!(
        output.iter().any(|value| value.contains("e-marker")),
        "{output:?}"
    );

    let prompt = "Read e in another chat.";
    script.rounds.lock().unwrap().insert(
        prompt.into(),
        vec![read("e", &other.join("e.txt").to_string_lossy())],
    );
    let id = paused(&s, "general", prompt).await?;
    approve(&s, "general", "deny", None).await?;
    delivered(&s, "general", &id).await?;
    s.finish().await?;
    server.abort();
    Ok(())
}
