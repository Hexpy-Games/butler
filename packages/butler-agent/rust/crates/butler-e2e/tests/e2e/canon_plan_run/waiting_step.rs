use super::*;
use crate::canon_link::{setup, stub::Script};
use butler_e2e::e2e::scenario::Scenario;
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::Value;
use std::{
    sync::atomic::Ordering,
    time::{Duration, Instant},
};

fn app_db(s: &Scenario) -> Result<Connection, HarnessError> {
    Ok(Connection::open(
        s.sandbox.data.join("app-server/butler-client.sqlite"),
    )?)
}

fn canon_db(s: &Scenario) -> Result<Connection, HarnessError> {
    Ok(Connection::open(
        s.sandbox.data.join("agent-runtime/btcc.sqlite"),
    )?)
}

fn row(
    s: &Scenario,
    chat: &str,
    epic: &str,
) -> Result<Option<(String, String, String)>, HarnessError> {
    Ok(app_db(s)?.query_row(
        "SELECT id,client_message_id,state FROM session_queued_messages WHERE chat_id=?1 AND text=?2 ORDER BY rowid DESC LIMIT 1",
        params![chat, format!("canon:epic/{epic}")],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    ).optional()?)
}

async fn wait_for<T>(
    mut check: impl FnMut() -> Result<Option<T>, HarnessError>,
    what: &str,
) -> Result<T, HarnessError> {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        if let Some(value) = check()? {
            return Ok(value);
        }
        assert!(Instant::now() < deadline, "{what}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

async fn wait_row(
    s: &Scenario,
    chat: &str,
    epic: &str,
    states: &[&str],
) -> Result<(String, String, String), HarnessError> {
    wait_for(
        || Ok(row(s, chat, epic)?.filter(|(_, _, state)| states.contains(&state.as_str()))),
        &format!("queued message for {epic} did not reach {states:?}"),
    )
    .await
}

fn turns(s: &Scenario, chat: &str, epic: &str) -> Result<i64, HarnessError> {
    Ok(app_db(s)?.query_row(
        "SELECT count(*) FROM turns t JOIN messages m ON m.id=t.user_message_id WHERE t.chat_id=?1 AND m.text=?2",
        params![chat, format!("canon:epic/{epic}")],
        |r| r.get(0),
    )?)
}

async fn start_now(s: &Scenario, chat: &str, epic: &str) -> Result<(), HarnessError> {
    data(
        s.gw.post(
            &format!("/sessions/{chat}/canon/queue"),
            json!({"op":"start_now","epic_id":epic}),
        )
        .await?,
        200,
    );
    Ok(())
}

async fn t1(s: &Scenario, script: &Script, chat: &str) -> Result<String, HarnessError> {
    script.hold_report.store(true, Ordering::SeqCst);
    let turn = s.gw.say_turn(chat, "What does this mean?").await?;
    script.wait_reporting().await;
    Ok(turn)
}

async fn stop(s: &Scenario, chat: &str, turn: &str) -> Result<(), HarnessError> {
    data(
        s.gw.post(&format!("/turns/{turn}/cancel"), json!({}))
            .await?,
        202,
    );
    s.gw.wait_terminal(chat, turn, Duration::from_secs(30))
        .await?;
    Ok(())
}

async fn wait_cancelled(s: &Scenario, turn: &str) -> Result<(), HarnessError> {
    wait_for(
        || {
            let state: Option<String> = canon_db(s)?
                .query_row(
                    "SELECT semantic_state FROM btcc_turns WHERE turn_id=?1",
                    [turn],
                    |r| r.get(0),
                )
                .optional()?;
            Ok((state.as_deref() == Some("cancelled")).then_some(()))
        },
        "the stopped Turn was not cancelled in BTCC",
    )
    .await
}

async fn queue(s: &Scenario, chat: &str) -> Result<Value, HarnessError> {
    Ok(data(
        s.gw.get(&format!("/sessions/{chat}/canon/queue")).await?,
        200,
    ))
}

fn item<'a>(view: &'a Value, epic: &str) -> Option<&'a Value> {
    view["chains"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|chain| chain["steps"].as_array().unwrap())
        .flat_map(|step| step["items"].as_array().unwrap())
        .find(|item| item["epic_id"] == epic)
}

async fn label(s: &Scenario, epic: &str, status: &str) -> Result<(), HarnessError> {
    let path = format!("/canon/epics/{epic}");
    let current = data(s.gw.get(&path).await?, 200);
    data(
        s.gw.patch(
            &path,
            json!({"expected_revision":current["revision"],"status":status}),
        )
        .await?,
        200,
    );
    Ok(())
}

async fn delete_epic(s: &Scenario, epic: &str, status: u16) -> Result<(), HarnessError> {
    let path = format!("/canon/epics/{epic}");
    let current = data(s.gw.get(&path).await?, 200);
    data(
        s.gw.send(
            reqwest::Method::DELETE,
            &path,
            Some(json!({"expected_revision":current["revision"]}).to_string()),
        )
        .await?,
        status,
    );
    Ok(())
}

#[tokio::test]
async fn waiting_step_follows_its_epic() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    {
        let (s, script, server, first, chat) = setup("WAITING-DONE", false, false).await?;
        script.release();
        let turn = t1(&s, &script, &chat).await?;
        start_now(&s, &chat, &first).await?;
        let (id, client, _) = wait_row(&s, &chat, &first, &["queued"]).await?;
        stop(&s, &chat, &turn).await?;
        label(&s, &first, "done").await?;
        assert!(item(&queue(&s, &chat).await?, &first).is_none());
        wait_row(&s, &chat, &first, &["deleted", "failed"]).await?;
        let question = s.gw.say_turn(&chat, "What does this mean?").await?;
        s.gw.wait_terminal(&chat, &question, Duration::from_secs(30))
            .await?;
        assert_eq!(turns(&s, &chat, &first)?, 0);

        start_now(&s, &chat, &first).await?;
        wait_done(&s, &chat, 1).await?;
        assert_eq!(turns(&s, &chat, &first)?, 1);
        let new_client: String = app_db(&s)?.query_row(
            "SELECT client_message_id FROM session_queued_messages WHERE chat_id=?1 AND text=?2 AND id<>?3",
            params![chat, format!("canon:epic/{first}"), id],
            |r| r.get(0),
        )?;
        assert_ne!(new_client, client);
        s.finish().await?;
        server.abort();
    }
    {
        let (s, script, server, first, chat) = setup("WAITING-BUSY", false, false).await?;
        script.release();
        let turn = t1(&s, &script, &chat).await?;
        start_now(&s, &chat, &first).await?;
        wait_row(&s, &chat, &first, &["queued"]).await?;
        label(&s, &first, "cancelled").await?;
        script.finish_report();
        s.gw.wait_terminal(&chat, &turn, Duration::from_secs(30))
            .await?;
        wait_row(&s, &chat, &first, &["deleted", "failed"]).await?;
        assert_eq!(turns(&s, &chat, &first)?, 0);
        s.finish().await?;
        server.abort();
    }
    {
        let (s, script, server, first, chat) = setup("WAITING-DELETE", false, false).await?;
        script.release();
        let turn = t1(&s, &script, &chat).await?;
        start_now(&s, &chat, &first).await?;
        wait_row(&s, &chat, &first, &["queued"]).await?;
        stop(&s, &chat, &turn).await?;
        wait_cancelled(&s, &turn).await?;
        assert_eq!(
            item(&queue(&s, &chat).await?, &first).unwrap()["waiting_to_start"],
            true
        );
        delete_epic(&s, &first, 200).await?;
        wait_row(&s, &chat, &first, &["deleted", "failed"]).await?;
        s.finish().await?;
        server.abort();
    }
    {
        let (s, script, server, first, chat) = setup("WAITING-REMOVE", false, false).await?;
        script.release();
        let turn = t1(&s, &script, &chat).await?;
        start_now(&s, &chat, &first).await?;
        wait_row(&s, &chat, &first, &["queued"]).await?;
        stop(&s, &chat, &turn).await?;
        let view = queue(&s, &chat).await?;
        data(s.gw.post(&format!("/sessions/{chat}/canon/queue/edits"), json!({"op":"delete","epic_id":first,"expected_graph_revision":view["graph_revision"]})).await?, 200);
        assert!(item(&queue(&s, &chat).await?, &first).is_none());
        wait_row(&s, &chat, &first, &["deleted", "failed"]).await?;
        let question = s.gw.say_turn(&chat, "What does this mean?").await?;
        s.gw.wait_terminal(&chat, &question, Duration::from_secs(30))
            .await?;
        assert_eq!(turns(&s, &chat, &first)?, 0);
        s.finish().await?;
        server.abort();
    }
    {
        let (s, script, server, first, chat) = setup("WAITING-MEMBER", false, false).await?;
        let (plan_id, epics) = plan(&s, &script, &first).await?;
        unfinished::run_plan(&s, &chat, &plan_id).await?;
        script.wait_held().await;
        label(&s, &epics[1], "cancelled").await?;
        assert!(item(&queue(&s, &chat).await?, &epics[1]).is_none());
        script.release();
        wait_done(&s, &chat, 2).await?;
        assert_eq!(turns(&s, &chat, &epics[1])?, 0);
        assert_eq!(turns(&s, &chat, &epics[2])?, 1);
        s.finish().await?;
        server.abort();
    }
    Ok(())
}

fn panel(s: &Scenario, source: &str) -> Result<Option<String>, HarnessError> {
    Ok(app_db(s)?.query_row(
        "SELECT json_extract(payload_json,'$.panel.state') FROM app_initiated_messages WHERE kind='canon_hold' AND source_key=?1",
        [source],
        |r| r.get(0),
    ).optional()?)
}

#[tokio::test]
async fn held_step_row_never_starts() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (s, script, server, first, chat) = setup("WAITING-HELD", false, false).await?;
    let (plan_id, epics) = plan(&s, &script, &first).await?;
    unfinished::run_plan(&s, &chat, &plan_id).await?;
    script.wait_held().await;
    for epic in &epics[1..] {
        let view = queue(&s, &chat).await?;
        data(s.gw.post(&format!("/sessions/{chat}/canon/queue/edits"), json!({"expected_graph_revision":view["graph_revision"],"op":"join_stack","epic_id":epic,"target_epic_id":first})).await?, 200);
        wait_row(&s, &chat, epic, &["queued"]).await?;
    }
    data(
        s.gw.post(&format!("/sessions/{chat}/archive"), json!({}))
            .await?,
        200,
    );
    stop_paths::wait_nothing_runs(&s).await?;
    script.release();
    let mut sources = Vec::new();
    for epic in &epics {
        sources.push(wait_for(|| {
            let source: Option<String> = canon_db(&s)?.query_row(
                "SELECT question_message_id FROM canon_session_queue WHERE epic_id=?1 AND hold_reason='cancelled' AND question_message_id IS NOT NULL",
                [epic],
                |r| r.get(0),
            ).optional()?;
            if let Some(source) = source
                && panel(&s, &source)?.as_deref() == Some("pending")
            {
                return Ok(Some(source));
            }
            Ok(None)
        }, &format!("pending cancelled hold for {epic}")).await?);
    }
    data(
        s.gw.patch(&format!("/sessions/{chat}"), json!({"archived":false}))
            .await?,
        200,
    );
    for epic in &epics[1..] {
        assert_eq!(row(&s, &chat, epic)?.unwrap().2, "queued");
    }
    data(
        s.gw.post(
            &format!("/sessions/{chat}/canon/queue/holds/{}", epics[1]),
            json!({"decision":"delete"}),
        )
        .await?,
        200,
    );
    for epic in &epics[1..] {
        wait_row(&s, &chat, epic, &["deleted", "failed"]).await?;
    }
    let (state, reason): (String, String) = wait_for(|| {
        Ok(canon_db(&s)?.query_row(
            "SELECT state,hold_reason FROM canon_session_queue WHERE epic_id=?1 AND turn_ended_at IS NOT NULL",
            [&epics[2]],
            |r| Ok((r.get(0)?, r.get(1)?)),
        ).optional()?)
    }, "third step did not receive a terminal receipt").await?;
    assert_eq!(state, "running");
    assert_eq!(reason, "cancelled");
    assert_eq!(turns(&s, &chat, &epics[1])?, 0);
    assert_eq!(turns(&s, &chat, &epics[2])?, 0);
    wait_for(
        || Ok((panel(&s, &sources[1])?.as_deref() == Some("deleted")).then_some(())),
        "second hold panel was not deleted",
    )
    .await?;
    assert_eq!(panel(&s, &sources[2])?.as_deref(), Some("pending"));
    assert_eq!(
        app_db(&s)?.query_row::<i64, _, _>(
            "SELECT count(*) FROM app_initiated_messages WHERE kind='canon_hold'",
            [],
            |r| r.get(0),
        )?,
        3
    );
    data(
        s.gw.post(
            &format!("/sessions/{chat}/canon/queue/holds/{}", epics[2]),
            json!({"decision":"continue"}),
        )
        .await?,
        200,
    );
    wait_for(
        || Ok((panel(&s, &sources[2])?.as_deref() == Some("continued")).then_some(())),
        "third hold panel was not continued",
    )
    .await?;
    assert_eq!(turns(&s, &chat, &epics[2])?, 0);
    s.finish().await?;
    server.abort();
    Ok(())
}

mod requires_e2e_fixtures;
