use super::stub::{self, call};
use super::{approve, assert_counts, delivered, outputs, paused, read};
use butler_e2e::e2e::{
    HarnessError,
    cassette::Cassette,
    harness_error,
    scenario::{Access, Scenario, Setup},
};
use butler_platform::{
    command_sandbox::{self, WINDOWS_SHELL},
    secure_fs::canonicalize,
};
use serde_json::{Value, json};
use std::time::Duration;

/// The pending card of this chat that is not `seen` (the next card of the same turn).
async fn next_card(s: &Scenario, chat: &str, seen: &str) -> Result<Value, HarnessError> {
    tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            for card in s.gw.approval_requests(chat).await? {
                if card["request_ref"].as_str() != Some(seen) {
                    return Ok(card);
                }
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .map_err(|_| harness_error("Timed out waiting for the next approval card"))?
}

#[tokio::test]
async fn write_grant_covers_later_writes_in_the_folder() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (url, script, server) = stub::start().await?;
    let setup = Setup::new("FOLDER-GRANTS-WRITE")?
        .access(Access::AskExceptReads)
        .stub_cassette(Cassette::load("TOOL-01")?)
        .env("BUTLER_CHATGPT_API_BASE_URL", format!("{url}/v1"));
    let home = &setup.sandbox.home;
    let project = home.join("project");
    let downloads = home.join("Downloads");
    let other = home.join("Other");
    for folder in [&project, &downloads, &other] {
        std::fs::create_dir_all(folder)?;
    }
    std::fs::write(other.join("note.txt"), "note")?;
    let mut s = setup.start().await?;
    let chat = crate::project_workspace::stub::bind_project(&mut s, &project).await?;
    let first_download = downloads.join("a.txt");
    let second_download = downloads.join("b.txt");
    let after_read = other.join("c.txt");
    let later_write = other.join("e.txt");
    script.rounds.lock().unwrap().extend([
        (
            "Write a.".into(),
            vec![call(
                "a",
                "write_file",
                &json!({"path":first_download,"content":"a"}),
            )],
        ),
        (
            "Write b.".into(),
            vec![call(
                "b",
                "write_file",
                &json!({"path":second_download,"content":"b"}),
            )],
        ),
        (
            "Read a.".into(),
            vec![read("read-a", &first_download.to_string_lossy())],
        ),
        (
            "다운로드 폴더 정리".into(),
            vec![
                read("note", &other.join("note.txt").to_string_lossy()),
                call("c", "write_file", &json!({"path":after_read,"content":"c"})),
            ],
        ),
        (
            "Write e.".into(),
            vec![call(
                "e",
                "write_file",
                &json!({"path":later_write,"content":"e"}),
            )],
        ),
    ]);
    let id = paused(&s, &chat, "Write a.").await?;
    let cards = s.gw.approval_requests(&chat).await?;
    let operation = &cards[0]["approval"]["operation"];
    assert_eq!(
        operation["write_folders"],
        json!([canonicalize(&downloads)?])
    );
    assert!(operation.get("read_folders").is_none());
    assert!(operation.get("command_folders").is_none());
    approve(&s, &chat, "allow", Some("always")).await?;
    delivered(&s, &chat, &id).await?;
    assert!(first_download.exists());

    let id = s.gw.say_turn(&chat, "Write b.").await?;
    delivered(&s, &chat, &id).await?;
    assert_counts(&s, &id, 0, 0)?;
    assert!(second_download.exists());

    let id = paused(&s, &chat, "Read a.").await?;
    approve(&s, &chat, "deny", None).await?;
    delivered(&s, &chat, &id).await?;

    let id = paused(&s, &chat, "다운로드 폴더 정리").await?;
    let cards = s.gw.approval_requests(&chat).await?;
    let first_ref = cards[0]["request_ref"].as_str().unwrap();
    approve(&s, &chat, "allow", None).await?;
    let card = next_card(&s, &chat, first_ref).await?;
    assert_eq!(
        card["approval"]["operation"]["write_folders"],
        json!([canonicalize(&other)?])
    );
    approve(&s, &chat, "allow", Some("always")).await?;
    delivered(&s, &chat, &id).await?;
    assert!(after_read.exists());
    assert_counts(&s, &id, 2, 0)?;

    let id = s.gw.say_turn(&chat, "Write e.").await?;
    delivered(&s, &chat, &id).await?;
    assert_counts(&s, &id, 0, 0)?;
    assert!(later_write.exists());
    s.finish().await?;
    server.abort();
    Ok(())
}

#[tokio::test]
async fn command_grant_runs_contained() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    butler_e2e::skip_unless!(
        !WINDOWS_SHELL && command_sandbox::folder_write_available(),
        "folder-write sandbox required"
    );
    let (url, script, server) = stub::start().await?;
    let setup = Setup::new("FOLDER-GRANTS-COMMAND")?
        .access(Access::AskExceptReads)
        .stub_cassette(Cassette::load("TOOL-01")?)
        .env("BUTLER_CHATGPT_API_BASE_URL", format!("{url}/v1"));
    let home = setup.sandbox.home.clone();
    let folder = home.join("project");
    let downloads = home.join("Downloads");
    std::fs::create_dir_all(&folder)?;
    std::fs::create_dir_all(&downloads)?;
    let mut s = setup.start().await?;
    let chat = crate::project_workspace::stub::bind_project(&mut s, &folder).await?;
    let project = folder.join("작업 Project");
    for n in [1, 2, 3] {
        let escape = home.join(format!("escape{n}.txt"));
        let project_file = project.join(format!("p{n}.txt"));
        std::fs::write(
            downloads.join(format!("w{n}.sh")),
            format!(
                "touch made{n}.txt; echo x > '{}'; echo x > '{}'",
                escape.display(),
                project_file.display()
            ),
        )?;
    }
    script.rounds.lock().unwrap().extend([
        ("Run script one.".into(), vec![call("one", "run_command", &json!({"command":"sh w1.sh","cwd":downloads,"state_effect":"mutation","summary":"Run"}))]),
        ("Run script two.".into(), vec![call("two", "run_command", &json!({"command":"sh w2.sh","cwd":downloads,"state_effect":"mutation","summary":"Run"}))]),
        ("Run script three.".into(), vec![call("three", "run_command", &json!({"command":"sh w3.sh","cwd":downloads,"state_effect":"mutation","summary":"Run"}))]),
        ("Write d.".into(), vec![call("d", "write_file", &json!({"path":downloads.join("d.txt"),"content":"d"}))]),
    ]);
    let prompt = "Run script one.";
    let id = paused(&s, &chat, prompt).await?;
    let cards = s.gw.approval_requests(&chat).await?;
    let operation = &cards[0]["approval"]["operation"];
    assert_eq!(
        operation["command_folders"],
        json!([canonicalize(&downloads)?])
    );
    assert!(operation.get("rule_prefixes").is_none());
    approve(&s, &chat, "allow", Some("always")).await?;
    delivered(&s, &chat, &id).await?;
    assert!(downloads.join("made1.txt").exists());
    assert!(!home.join("escape1.txt").exists());
    assert!(!project.join("p1.txt").exists());
    let output = outputs(&s, &chat, &id, &script, prompt).await?.join("\n");
    assert!(output.contains("project_write_contained"), "{output}");

    let id = s.gw.say_turn(&chat, "Run script two.").await?;
    delivered(&s, &chat, &id).await?;
    assert_counts(&s, &id, 0, 0)?;
    assert!(downloads.join("made2.txt").exists());
    assert!(!home.join("escape2.txt").exists());
    assert!(!project.join("p2.txt").exists());

    let reply =
        s.gw.patch("/settings", json!({"command_sandbox_enabled":false}))
            .await?;
    assert_eq!(reply.status, 200);
    let id = paused(&s, &chat, "Run script three.").await?;
    let cards = s.gw.approval_requests(&chat).await?;
    assert!(
        cards[0]["approval"]["operation"]
            .get("command_folders")
            .is_none()
    );
    assert!(!downloads.join("made3.txt").exists());
    approve(&s, &chat, "deny", None).await?;
    delivered(&s, &chat, &id).await?;
    assert!(!downloads.join("made3.txt").exists());
    let reply =
        s.gw.patch("/settings", json!({"command_sandbox_enabled":true}))
            .await?;
    assert_eq!(reply.status, 200);

    let id = paused(&s, &chat, "Write d.").await?;
    approve(&s, &chat, "deny", None).await?;
    delivered(&s, &chat, &id).await?;
    s.finish().await?;
    server.abort();
    Ok(())
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn command_grant_asks_in_tier_l() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (url, script, server) = stub::start().await?;
    let setup = Setup::new("FOLDER-GRANTS-COMMAND-TIER-L")?
        .access(Access::AskExceptReads)
        .stub_cassette(Cassette::load("TOOL-01")?)
        .env("BUTLER_CHATGPT_API_BASE_URL", format!("{url}/v1"))
        .env("BUTLER_TEST_SANDBOX_FORCE_L", "1");
    let project = setup.sandbox.home.join("project");
    let downloads = setup.sandbox.home.join("Downloads");
    std::fs::create_dir_all(&project)?;
    std::fs::create_dir_all(&downloads)?;
    let mut s = setup.start().await?;
    let chat = crate::project_workspace::stub::bind_project(&mut s, &project).await?;
    let db = rusqlite::Connection::open(s.sandbox.data.join("agent-runtime/btcc.sqlite"))?;
    db.execute(
        "INSERT INTO btcc_permission_rules (rule_id, effect, kind, pattern, created_at)
         VALUES ('tier-l-command-grant', 'allow', 'command_folder', ?1, CURRENT_TIMESTAMP)",
        [canonicalize(&downloads)?.to_string_lossy().as_ref()],
    )?;
    drop(db);
    let prompt = "Make the marker.";
    script.rounds.lock().unwrap().insert(
        prompt.into(),
        vec![call(
            "marker",
            "run_command",
            &json!({"command":"touch made.txt","cwd":downloads,"state_effect":"mutation","summary":"Make the marker"}),
        )],
    );
    paused(&s, &chat, prompt).await?;
    let cards = s.gw.approval_requests(&chat).await?;
    assert!(
        cards[0]["approval"]["operation"]
            .get("command_folders")
            .is_none()
    );
    assert!(!downloads.join("made.txt").exists());
    s.finish().await?;
    server.abort();
    Ok(())
}

#[tokio::test]
async fn change_grants_refuse_folders_holding_butler() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (url, script, server) = stub::start().await?;
    let setup = Setup::new("FOLDER-GRANTS-PROTECTED")?
        .access(Access::AskExceptReads)
        .stub_cassette(Cassette::load("TOOL-01")?)
        .env("BUTLER_CHATGPT_API_BASE_URL", format!("{url}/v1"));
    let project = setup.sandbox.home.join("project");
    std::fs::create_dir_all(&project)?;
    let mut s = setup.start().await?;
    let chat = crate::project_workspace::stub::bind_project(&mut s, &project).await?;
    let root = s.sandbox.data.parent().unwrap();
    let y = root.join("y.txt");
    std::fs::write(&y, "y")?;
    script.rounds.lock().unwrap().extend([
        (
            "Write x.".into(),
            vec![call(
                "x",
                "write_file",
                &json!({"path":root.join("x.txt"),"content":"x"}),
            )],
        ),
        ("Read y.".into(), vec![read("y", &y.to_string_lossy())]),
    ]);
    let id = paused(&s, &chat, "Write x.").await?;
    let cards = s.gw.approval_requests(&chat).await?;
    assert!(
        cards[0]["approval"]["operation"]
            .get("write_folders")
            .is_none()
    );
    approve(&s, &chat, "deny", None).await?;
    delivered(&s, &chat, &id).await?;

    let id = paused(&s, &chat, "Read y.").await?;
    let cards = s.gw.approval_requests(&chat).await?;
    assert_eq!(
        cards[0]["approval"]["operation"]["read_folders"],
        json!([canonicalize(root)?])
    );
    approve(&s, &chat, "deny", None).await?;
    delivered(&s, &chat, &id).await?;
    s.finish().await?;
    server.abort();
    Ok(())
}
