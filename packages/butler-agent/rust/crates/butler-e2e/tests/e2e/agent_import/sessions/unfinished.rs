use super::fixture::*;
use butler_e2e::e2e::{HarnessError, scenario::Scenario};
use serde_json::json;

#[tokio::test]
async fn unfinished_import_leaves_nothing() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let setup = setup("SESSION-IMPORT-INTERRUPTED")?;
    let home = &setup.sandbox.home;
    let sizes = [1, 512, 512];
    let stop_ids = conversations(home, "stop", &sizes)?;
    let delete_ids = conversations(home, "delete", &sizes)?;
    let archive_ids = conversations(home, "archive", &sizes)?;
    let crash_ids = conversations(home, "restart", &sizes)?;
    let mut s = setup.start().await?;

    let run = start(&s, &stop_ids).await?;
    let half = pending(&s, &run, 1).await?;
    assert_hidden(&s, &half.0).await?;
    value(&s, "/stop", Some(json!({}))).await?;
    let stopped = finished(&s, &run).await?;
    assert_eq!(stopped["stopped"], true);
    assert_eq!(stopped["imported"], 1);
    assert_removed(&s, &run, &[half]).await?;

    let run = start(&s, &delete_ids).await?;
    let half = pending(&s, &run, 1).await?;
    let full = stored_chat(&s, &delete_ids[0])?;
    let project = project_of(&s, &half.0)?;
    assert_hidden(&s, &half.0).await?;
    let deleted =
        s.gw.delete(&format!("/projects/{project}?permanent=true"))
            .await?;
    assert_eq!(deleted.status, 200, "{}", deleted.text);
    assert_removed(&s, &run, &[half, full]).await?;
    assert_eq!(stored_imports(&s, &run)?, 0);

    let run = start(&s, &archive_ids).await?;
    let half = pending(&s, &run, 1).await?;
    let project = project_of(&s, &half.0)?;
    let archived =
        s.gw.post(&format!("/projects/{project}/archive"), json!({}))
            .await?;
    assert_eq!(archived.status, 200, "{}", archived.text);
    let result = finished(&s, &run).await?;
    assert!(
        result["skipped_with_project"].as_u64().unwrap() >= 1,
        "{result}"
    );
    assert_eq!(result["new_projects"], 1);
    let (path_count, archived): (i64, bool) = app(&s)?.query_row(
        "SELECT (SELECT count(*) FROM projects WHERE workspace_path=p.workspace_path),p.archived
         FROM projects p WHERE p.id=?1",
        [&project],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    assert_eq!((path_count, archived), (1, true));
    check_archived_import(&s, &run, half, sizes[1]).await?;

    let run = start(&s, &crash_ids).await?;
    let half = pending(&s, &run, 1).await?;
    let full = stored_chat(&s, &crash_ids[0])?;
    assert_hidden(&s, &half.0).await?;
    s.crash_and_restart().await?;
    let recovered = finished(&s, &run).await?;
    assert_eq!(recovered["imported"], 1);
    assert_removed(&s, &run, &[half]).await?;
    assert_eq!(view(&s, &full.0).await?.status, 200);
    undo(&s, &run).await?;
    let undone = finished(&s, &run).await?;
    assert_eq!(undone["removed"], 1);
    assert_removed(&s, &run, &[full]).await?;
    s.finish().await
}

fn project_of(s: &Scenario, chat: &str) -> Result<String, HarnessError> {
    Ok(
        app(s)?.query_row("SELECT project_id FROM chats WHERE id=?1", [chat], |row| {
            row.get(0)
        })?,
    )
}

fn stored_chat(s: &Scenario, id: &str) -> Result<(String, String), HarnessError> {
    Ok(app(s)?.query_row(
        "SELECT c.id,c.conversation_session_id FROM chats c JOIN app_agent_session_imports i
         ON c.id=i.chat_id WHERE i.source_session_id=?1 AND i.state='ready'",
        [id],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?)
}

fn stored_imports(s: &Scenario, run: &str) -> Result<i64, HarnessError> {
    Ok(app(s)?.query_row(
        "SELECT count(*) FROM app_agent_session_imports WHERE run_id=?1",
        [run],
        |row| row.get(0),
    )?)
}

async fn assert_hidden(s: &Scenario, chat: &str) -> Result<(), HarnessError> {
    for path in ["/sessions", "/navigation"] {
        let listed = s.gw.get(path).await?;
        assert_eq!(listed.status, 200, "{}", listed.text);
        assert!(
            !listed.text.contains(chat),
            "pending chat {chat} showing in {path}"
        );
    }
    Ok(())
}

fn assert_no_pending(s: &Scenario, run: &str) -> Result<(), HarnessError> {
    let pending: i64 = app(s)?.query_row(
        "SELECT count(*) FROM app_agent_session_imports WHERE run_id=?1 AND state='pending'",
        [run],
        |row| row.get(0),
    )?;
    assert_eq!(pending, 0, "unfinished app import rows");
    Ok(())
}

async fn assert_removed(
    s: &Scenario,
    run: &str,
    chats: &[(String, String)],
) -> Result<(), HarnessError> {
    let db = app(s)?;
    wait_run(s, |status| {
        if status["state"] != "idle" || status["run_id"] != run {
            return Ok(false);
        }
        for (chat, _) in chats {
            let receipt: bool = db.query_row(
                "SELECT EXISTS(SELECT 1 FROM app_session_delete_cleanups WHERE session_id=?1)",
                [chat],
                |row| row.get(0),
            )?;
            if receipt {
                return Ok(false);
            }
        }
        Ok(true)
    })
    .await?;
    assert_no_pending(s, run)?;
    let conversation = conversation(s)?;
    for (chat, session) in chats {
        assert_hidden(s, chat).await?;
        assert_eq!(view(s, chat).await?.status, 404);
        let app_rows: i64 = db.query_row(
            "SELECT (SELECT count(*) FROM chats WHERE id=?1)
              +(SELECT count(*) FROM messages WHERE chat_id=?1)
              +(SELECT count(*) FROM app_agent_session_imports WHERE chat_id=?1)",
            [chat],
            |row| row.get(0),
        )?;
        let conversation_rows: i64 = conversation.query_row(
            "SELECT (SELECT count(*) FROM conversation_sessions WHERE id=?1)
              +(SELECT count(*) FROM conversation_turns WHERE session_id=?1)
              +(SELECT count(*) FROM conversation_bindings WHERE conversation_session_id=?1)
              +(SELECT count(*) FROM conversation_messages WHERE session_id=?1)",
            [session],
            |row| row.get(0),
        )?;
        assert_eq!(
            (app_rows, conversation_rows),
            (0, 0),
            "rows left for {chat}"
        );
    }
    Ok(())
}

async fn check_archived_import(
    s: &Scenario,
    run: &str,
    half: (String, String),
    expected_turns: usize,
) -> Result<(), HarnessError> {
    assert_no_pending(s, run)?;
    let app = app(s)?;
    let still_exists: bool = app.query_row(
        "SELECT EXISTS(SELECT 1 FROM app_agent_session_imports WHERE chat_id=?1)",
        [&half.0],
        |row| row.get(0),
    )?;
    if still_exists {
        let app_messages: usize = app.query_row(
            "SELECT count(*) FROM messages WHERE chat_id=?1",
            [&half.0],
            |row| row.get(0),
        )?;
        let conversation_messages: usize = conversation(s)?.query_row(
            "SELECT count(*) FROM conversation_messages WHERE session_id=?1",
            [&half.1],
            |row| row.get(0),
        )?;
        assert_eq!(
            app_messages,
            expected_turns * 2,
            "archived import has partial App messages"
        );
        assert_eq!(
            conversation_messages,
            expected_turns * 2,
            "archived import has partial conversation messages"
        );
        assert_eq!(view(s, &half.0).await?.status, 200);
    } else {
        assert_removed(s, run, &[half]).await?;
    }
    Ok(())
}
