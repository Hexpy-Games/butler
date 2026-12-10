//! A read-only label the host cannot enforce asks as a change request.
use super::stub::{self, call};
use butler_e2e::e2e::{
    HarnessError,
    cassette::Cassette,
    scenario::{Access, Setup},
};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

const ASK: &str = "Organize the folder.";

#[tokio::test]
async fn steward_read_labelled_move_asks_as_change_without_read_sandbox() -> Result<(), HarnessError>
{
    butler_e2e::gate!();
    let (url, script, server) = stub::start().await?;
    let s = Setup::new("UNENFORCED-READ-LABEL")?
        .access(Access::AskAlways)
        .clock_after_daily_jobs("2026-09-27T12:00:00.000Z")?
        .stub_cassette(Cassette::load("TOOL-01")?)
        .env("BUTLER_CHATGPT_API_BASE_URL", format!("{url}/v1"))
        .env("BUTLER_TEST_READ_SANDBOX", "unavailable")
        .start()
        .await?;
    {
        let mut rounds = script.rounds.lock().unwrap();
        rounds.insert(ASK.into(), vec![call("handoff", "delegate_to_steward",
            &json!({"request":"Organize the folder","checks":["Organized"],"safe_title":"Organize"}))]);
        rounds.insert("role: steward".into(), vec![
            call("plan", "replace_work_plan", &json!({"objective":"Organize","execution_mode":"direct",
                "actions":[{"action_key":"org","description":"Organize","dependency_keys":[]}],"checks":["Organized"]})),
            call("review", "record_work_review", &json!({"subject":"plan","verdict":"accept","summary":"Ready"})),
            call("move", "run_command", &json!({"command":"mv a.txt a-moved.txt","cwd":".","state_effect":"read_only","summary":"Move a"})),
            call("done", "record_work_disposition", &json!({"work_id":"{{WORK}}","disposition":"completed",
                "summary":"Organized","action_updates":[{"action_key":"org","status":"done"}],"remaining_actions":[],"followups":[]})),
        ]);
    }
    s.gw.say_turn("general", ASK).await?;
    let deadline = Instant::now() + Duration::from_secs(30);
    let card = loop {
        if let Some(card) = s.gw.approval_requests("general").await?.into_iter().next() {
            break card;
        }
        assert!(
            Instant::now() < deadline,
            "no approval card\n{}",
            s.agent.logs()
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    assert_eq!(card["approval"]["action_kind"], "run_command", "{card}");
    assert_eq!(
        card["approval"]["examples"],
        json!(["mv a.txt a-moved.txt"]),
        "{card}"
    );
    assert!(card["approval"]["command_access"].is_null(), "{card}");
    assert_eq!(card["approval"]["operation"]["access"], "change", "{card}");
    let db = rusqlite::Connection::open(s.sandbox.data.join("agent-runtime/btcc.sqlite"))?;
    let folder: String = db.query_row(
        "SELECT workspace_path FROM btcc_authority_requests WHERE request_ref=?1",
        [card["request_ref"].as_str().unwrap()],
        |row| row.get(0),
    )?;
    drop(db);
    let folder = std::path::PathBuf::from(folder);
    // Created only now: the move can succeed only if it runs after Allow.
    std::fs::write(folder.join("a.txt"), "a")?;
    let reference = card["request_ref"].as_str().unwrap();
    let allowed =
        s.gw.post(
            &format!("/authority-requests/{reference}/allow?session_id=general"),
            json!({"scope":"once"}),
        )
        .await?;
    assert_eq!(allowed.status, 202, "{}", allowed.text);
    while !folder.join("a-moved.txt").is_file() {
        assert!(
            Instant::now() < deadline,
            "allowed move did not run\n{}",
            s.agent.logs()
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    s.finish().await?;
    server.abort();
    Ok(())
}

#[tokio::test]
async fn steward_classified_read_runs_before_plan_without_read_sandbox() -> Result<(), HarnessError>
{
    butler_e2e::gate!();
    let (url, script, server) = stub::start().await?;
    let setup = Setup::new("CLASSIFIED-READ-GATE")?
        .access(Access::AskExceptReads)
        .clock_after_daily_jobs("2026-09-27T12:00:00.000Z")?
        .stub_cassette(Cassette::load("TOOL-01")?)
        .env("BUTLER_CHATGPT_API_BASE_URL", format!("{url}/v1"))
        .env("BUTLER_TEST_READ_SANDBOX", "unavailable")
        .env("BUTLER_TEST_SECRET_READ_DENIAL", "unavailable");
    let parent = setup.sandbox.home.join("project");
    std::fs::create_dir(&parent)?;
    let mut s = setup.start().await?;
    let chat = crate::project_workspace::stub::bind_project(&mut s, &parent).await?;
    let project = parent.join("작업 Project");
    std::fs::write(project.join("a.txt"), "a")?;
    {
        let mut rounds = script.rounds.lock().unwrap();
        rounds.insert(ASK.into(), vec![call("handoff", "delegate_to_steward",
            &json!({"request":"Organize the folder","checks":["Organized"],"safe_title":"Organize"}))]);
        rounds.insert("role: steward".into(), vec![
            call("list", "run_command", &json!({"command":"ls","cwd":".","state_effect":"read_only","summary":"List"})),
            call("move", "run_command", &json!({"command":"mv a.txt a-moved.txt","cwd":".","state_effect":"read_only","summary":"Move a"})),
        ]);
    }
    s.gw.say_turn(&chat, ASK).await?;
    let deadline = Instant::now() + Duration::from_secs(30);
    let results = loop {
        assert!(
            s.gw.approval_requests(&chat).await?.is_empty(),
            "card raised\n{}",
            s.agent.logs()
        );
        let db = rusqlite::Connection::open(s.sandbox.data.join("agent-runtime/btcc.sqlite"))?;
        let rows = {
            let mut query = db.prepare("SELECT result_json FROM btcc_guided_tool_calls WHERE tool_name='run_command' AND result_json IS NOT NULL ORDER BY rowid")?;
            query
                .query_map([], |row| row.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()?
        };
        drop(db);
        if rows.len() == 2 {
            break rows;
        }
        assert!(
            Instant::now() < deadline,
            "steward commands did not finish\n{}",
            s.agent.logs()
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    let list: Value = serde_json::from_str(&results[0])?;
    assert_eq!(list["ok"], true, "{list}");
    assert!(
        list["stdout"].as_str().unwrap_or("").contains("a.txt"),
        "{list}"
    );
    let moved: Value = serde_json::from_str(&results[1])?;
    assert_eq!(
        moved["error"]["code"], "steward_plan_review_required",
        "{moved}"
    );
    assert!(project.join("a.txt").is_file());
    s.finish().await?;
    server.abort();
    Ok(())
}
