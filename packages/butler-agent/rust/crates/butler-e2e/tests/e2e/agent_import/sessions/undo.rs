use super::fixture::*;
use butler_e2e::e2e::{HarnessError, gateway::Reply, provider::title_response, scenario::Scenario};
use serde_json::json;
use std::time::Duration;

#[tokio::test]
async fn undo_keeps_continued_conversations() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let setup = setup("SESSION-IMPORT-UNDO")?;
    let ids = conversations(&setup.sandbox.home, "quartz", &[1, 512, 1])?;
    undo_race(setup.start().await?, &ids, false).await
}

#[tokio::test]
async fn import_works_on_an_existing_database() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let setup = setup("SESSION-IMPORT-UPGRADE")?;
    let ids = conversations(&setup.sandbox.home, "jasper", &[1, 512, 1])?;
    let mut s = setup.start().await?;
    s.agent.terminate().await?;
    app(&s)?.execute_batch(
        "DROP TRIGGER session_import_queue_guard;
         DROP TRIGGER session_import_turn_guard;
         DROP TRIGGER session_import_automation_guard;
         DROP TRIGGER session_import_relocation_guard;
         DROP VIEW app_pending_chats;
         DROP INDEX app_agent_session_imports_run_idx;
         DROP TABLE app_agent_session_imports;
         DROP TABLE app_agent_import_runs;",
    )?;
    conversation(&s)?.execute_batch(
        "DROP INDEX conversation_messages_imported_seq_idx;
         DELETE FROM conversation_schema_migrations WHERE version>11;
         UPDATE conversation_sessions SET schema_version=11;",
    )?;
    s.gw = s.agent.start_again().await?;
    undo_race(s, &ids, true).await
}

async fn undo_race(
    mut s: Scenario,
    ids: &[String],
    require_conflict: bool,
) -> Result<(), HarnessError> {
    s.provider()?
        .set_chat_responder(|_| Some(title_response("Noted.")));
    let run = start(&s, ids).await?;
    assert_eq!(finished(&s, &run).await?["imported"], 3);
    let continued = chat_id(&s, &ids[0])?;
    let erasing = chat_id(&s, &ids[1])?;
    let racing = chat_id(&s, &ids[2])?;
    let kept_text = "Hematite note continued in Butler.";
    assert_eq!(s.turn(&continued, kept_text).await?.1["state"], "delivered");
    s.restart().await?;

    undo(&s, &run).await?;
    let db = app(&s)?;
    wait_run(&s, |status| {
        let erasing = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM app_agent_session_imports WHERE chat_id=?1 AND state='pending')",
            [&erasing],
            |row| row.get::<_, bool>(0),
        )?;
        Ok(status["state"] == "undoing" && status["run_id"] == run && erasing)
    }).await?;

    let submissions = [
        (&erasing, "Citrine sent while the import is being erased."),
        (&racing, "Fluorite sent while undo is still running."),
    ];
    let (first, second) = tokio::try_join!(
        send(&s, submissions[0].0, submissions[0].1),
        send(&s, submissions[1].0, submissions[1].1),
    )?;
    if require_conflict {
        assert_eq!(first.status, 409, "{}", first.text);
        assert_eq!(first.error_code(), Some("session_import_pending"));
    }
    let undone = finished(&s, &run).await?;
    let mut kept = 1;
    assert_user_message(&s, &continued, kept_text).await?;
    for ((chat, text), reply) in submissions.into_iter().zip([first, second]) {
        match reply.status {
            202 => {
                kept += 1;
                let id = s.gw.accepted_turn(reply.data()).await?;
                let terminal =
                    s.gw.wait_terminal(chat, &id, Duration::from_secs(30))
                        .await?;
                assert_eq!(terminal["state"], "delivered", "{terminal}");
                assert_user_message(&s, chat, text).await?;
            }
            409 => assert_eq!(reply.error_code(), Some("session_import_pending")),
            404 => assert_eq!(view(&s, chat).await?.status, 404),
            _ => panic!("unexpected send response: {reply:?}"),
        }
        if reply.status != 202 {
            assert_eq!(view(&s, chat).await?.status, 404);
        }
    }
    assert_eq!(undone["kind"], "undo");
    assert_eq!(undone["kept"], kept);
    assert_eq!(undone["removed"], 3 - kept);
    let again = start(&s, ids).await?;
    let result = finished(&s, &again).await?;
    assert_eq!(result["imported"], 3 - kept);
    assert_eq!(result["already_there"], kept);
    assert_eq!(chat_id(&s, &ids[0])?, continued);
    s.finish().await
}

async fn send(s: &Scenario, chat: &str, text: &str) -> Result<Reply, HarnessError> {
    s.gw.post(
        "/messages",
        json!({"chat_id":chat,"text":text,"client_message_id":uuid::Uuid::new_v4().to_string()}),
    )
    .await
}

async fn assert_user_message(s: &Scenario, chat: &str, text: &str) -> Result<(), HarnessError> {
    assert_eq!(view(s, chat).await?.status, 200);
    let messages = s.gw.messages(chat).await?;
    assert_eq!(
        messages
            .iter()
            .filter(|row| row["role"] == "user" && row["text"] == text)
            .count(),
        1
    );
    Ok(())
}
