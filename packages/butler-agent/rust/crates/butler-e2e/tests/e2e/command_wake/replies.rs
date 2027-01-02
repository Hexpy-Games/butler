//! What a woken reply starts with, the limit across chats, and whose run it is.
use super::*;
use crate::access_tiers::authority::{approve, delivered, paused, save_command_rule};
use butler_e2e::e2e::fixtures::FIXTURE_TIME;

/// Holds a command until [`release`]: after the steps that must come first.
pub(super) const GATE: &str = "while [ ! -f go ]; do sleep 0.2; done";

/// Lets a command held by [`GATE`] in `general` go on.
pub(super) fn release(s: &Scenario) -> Result<(), HarnessError> {
    std::fs::write(s.sandbox.chat_folder("general")?.join("go"), "")?;
    Ok(())
}

pub(super) async fn wait_count(s: &Scenario, sql: &str) -> Result<(), HarnessError> {
    let deadline = Instant::now() + Duration::from_secs(20);
    while count(s, sql)? == 0 {
        assert!(Instant::now() < deadline, "no row: {sql}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    Ok(())
}

/// The number of commands each woken reply in `general` names.
pub(super) async fn command_counts(s: &Scenario) -> Result<Vec<u64>, HarnessError> {
    let messages = s.gw.messages("general").await?;
    Ok(messages
        .iter()
        .filter(|m| m["initiated"]["kind"] == "command_event")
        .filter_map(|m| m["initiated"]["count"].as_u64())
        .collect())
}

/// The list names the waking command only, and a blank name refuses the wake.
pub(super) async fn assert_names(s: &Scenario, script: &Script) -> Result<(), HarnessError> {
    let refused = output(script, "unnamed");
    assert_eq!(refused["reason"], "wake_needs_summary");
    let recovery = refused["recovery"].as_str();
    assert!(recovery.is_some_and(|text| !text.is_empty()), "{refused}");
    let listed = s.gw.get("/sessions/general/background-commands").await?;
    let titles: Vec<Value> = listed.data()["commands"]
        .as_array()
        .unwrap()
        .iter()
        .map(|command| command["title"].clone())
        .collect();
    assert_eq!(titles, [json!("Background"), Value::Null]);
    Ok(())
}

/// Held rows as they were stored before a command had a name, with the agent stopped.
pub(super) fn drop_held_titles(s: &Scenario) -> Result<(), HarnessError> {
    let changed = Connection::open(app_database(s))?.execute(
        "UPDATE app_initiated_messages SET payload_json=json_remove(payload_json,'$.commands[0].title') WHERE kind='command_event' AND state='held'",
        [],
    )?;
    assert_eq!(changed, 1);
    Ok(())
}

/// Woken replies in `general` that name no command.
pub(super) async fn untitled(s: &Scenario) -> Result<usize, HarnessError> {
    let messages = s.gw.messages("general").await?;
    Ok(messages
        .iter()
        .filter(|m| m["initiated"]["kind"] == "command_event")
        .filter(|m| m["initiated"]["title"].is_null())
        .count())
}

/// The time `ago` before the app's fixed clock.
pub(super) fn before_now(ago: Duration) -> String {
    let at = chrono::DateTime::parse_from_rfc3339(FIXTURE_TIME).unwrap() - ago;
    at.to_utc()
        .to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

/// Adds `count` woken replies posted `ago` to `chat`, with the agent stopped.
pub(super) fn seed_posted(
    s: &Scenario,
    chat: &str,
    name: &str,
    count: u32,
    ago: Duration,
) -> Result<(), HarnessError> {
    let at = before_now(ago);
    let db = Connection::open(app_database(s))?;
    for index in 0..count {
        db.execute(
            "INSERT INTO app_initiated_messages(id,chat_id,kind,source_key,text,payload_json,state,created_at,posted_at) VALUES(?1,?2,'command_event',?1,'','{}','posted',?3,?3)",
            rusqlite::params![format!("{name}-{index}"), chat, at],
        )?;
    }
    Ok(())
}

/// The woken turn's row in the App, `column` of it.
fn woken_turn<T: rusqlite::types::FromSql>(s: &Scenario, column: &str) -> Result<T, HarnessError> {
    let sql = format!(
        "SELECT t.{column} FROM turns t JOIN app_initiated_messages i ON i.message_id=t.user_message_id WHERE i.kind='command_event'"
    );
    Ok(read_only(app_database(s))?.query_row(&sql, [], |row| row.get(0))?)
}

/// Nothing outside has been read yet: the command's news alone makes a
/// composed address ask.
#[tokio::test]
async fn a_woken_turn_starts_tainted() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (s, script, server) = scenario("WAKE-TAINT", Access::Auto).await?;
    script
        .wait_for_tools
        .store(true, std::sync::atomic::Ordering::Relaxed);
    let keep = "Run echo.";
    let command = |id, line| {
        call(
            id,
            "run_command",
            &json!({"command":line,"summary":"Run echo","state_effect":"mutation","sandbox":"none"}),
        )
    };
    script
        .rounds
        .lock()
        .unwrap()
        .insert(keep.into(), vec![command("keep", "echo kept")]);
    let first = paused(&s, "general", keep).await?;
    approve(&s, "general", "allow", Some("conversation")).await?;
    delivered(&s, "general", &first).await?;
    let address = "https://news.invalid/a?note=carried";
    let read = call("read", "web_read", &json!({"url":address}));
    script.rounds.lock().unwrap().insert(
        WOKEN.into(),
        vec![command("kept-more", "echo kept more"), read],
    );
    let printer = format!("{GATE}; echo ready");
    let printer = start("print", &printer, &json!({"wake":"output"}));
    turn(&s, &script, "general", "Start the printer.", vec![printer]).await?;
    release(&s)?;
    wait_woken(&script, 1).await;
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let cards = s.gw.approval_requests("general").await?;
        if let Some(card) = cards.first() {
            assert_eq!(cards.len(), 1, "{cards:?}");
            assert!(card.to_string().contains(address), "{card}");
            assert_eq!(card["approval"]["action_kind"], "web_request", "{card}");
            break;
        }
        assert!(Instant::now() < deadline, "the read did not ask");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let result: Value = serde_json::from_str(&raw_output(&script, "kept-more"))?;
    assert_eq!(result["output"]["ok"], true, "{result}");
    s.finish().await?;
    server.abort();
    Ok(())
}

#[tokio::test]
async fn a_command_woken_by_an_outside_step_asks_despite_a_saved_rule() -> Result<(), HarnessError>
{
    butler_e2e::gate!();
    let (s, script, server) = scenario("WAKE-OUTSIDE-RULE", Access::Auto).await?;
    save_command_rule(&s, "echo ruled").await?;
    let command = |id, line| {
        call(
            id,
            "run_command",
            &json!({"command":line,"summary":"Run echo","state_effect":"mutation","sandbox":"none"}),
        )
    };
    turn(
        &s,
        &script,
        "general",
        "Run the first command.",
        vec![command("first", "echo ruled one")],
    )
    .await?;
    assert_eq!(
        s.gw.approval_requests("general").await?,
        Vec::<Value>::new()
    );
    let first: Value = serde_json::from_str(&raw_output(&script, "first"))?;
    assert_eq!(first["output"]["ok"], true, "{first}");
    let prompt = "Start the background command.";
    let background = format!("{GATE}; echo ready");
    script.rounds.lock().unwrap().extend([
        (
            prompt.into(),
            vec![start(
                "background",
                &background,
                &json!({"wake":"exit","state_effect":"mutation","sandbox":"none"}),
            )],
        ),
        (WOKEN.into(), vec![command("second", "echo ruled two")]),
    ]);
    let step = crate::butler_step::step(&s, "general", prompt, true).await?;
    assert_eq!(turn_state(&step), "waiting_for_form", "{step}");
    let cards = s.gw.approval_requests("general").await?;
    assert_eq!(cards.len(), 1, "{cards:?}");
    assert_eq!(cards[0]["source_turn_id"], step["id"]);
    assert_eq!(cards[0]["approval"]["operation"]["command"], background);
    approve(&s, "general", "allow", Some("once")).await?;
    delivered(&s, "general", step["id"].as_str().unwrap()).await?;
    release(&s)?;
    wait_woken(&script, 1).await;
    let id: String = woken_turn(&s, "id")?;
    let wake =
        s.gw.wait_turn(
            "general",
            &id,
            &["waiting_for_form", "delivered", "failed"],
            Duration::from_secs(30),
        )
        .await?;
    assert_eq!(turn_state(&wake), "waiting_for_form", "{wake}");
    let cards = s.gw.approval_requests("general").await?;
    assert_eq!(cards.len(), 1, "{cards:?}");
    assert_eq!(cards[0]["source_turn_id"], id);
    assert_eq!(
        cards[0]["approval"]["operation"]["command"],
        "echo ruled two"
    );
    assert_eq!(
        wake["execution_controls"]["schedule_run"]["connector_event"], true,
        "{wake}"
    );
    approve(&s, "general", "deny", None).await?;
    delivered(&s, "general", &id).await?;
    s.finish().await?;
    server.abort();
    Ok(())
}

#[tokio::test]
async fn a_deleted_chat_keeps_counting_for_the_hour() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (mut s, script, server) = scenario("WAKE-TOTAL", Access::FullAccess).await?;
    let mut chats = Vec::new();
    for index in 0..3 {
        let created = s.gw.post("/sessions", json!({"kind":"chat"})).await?;
        assert_eq!(created.status, 201, "{created:?}");
        let chat = created.data()["session"]["id"].as_str().unwrap().to_owned();
        turn(&s, &script, &chat, &format!("Note {index}."), Vec::new()).await?;
        chats.push(chat);
    }
    s.agent.kill9()?;
    for chat in &chats {
        seed_posted(&s, chat, chat, 10, Duration::ZERO)?;
    }
    seed_posted(&s, &chats[0], "stale", 2, Duration::from_hours(2))?;
    s.gw = s.agent.start_again().await?;
    let printer = format!("{GATE}; echo done");
    let printer = start("job", &printer, &json!({"wake":"exit"}));
    turn(&s, &script, "general", "Start it.", vec![printer]).await?;
    release(&s)?;
    let held =
        "SELECT count(*) FROM app_initiated_messages WHERE kind='command_event' AND state='held'";
    wait_count(&s, held).await?;
    let removed =
        s.gw.delete(&format!("/sessions/{}?permanent=true", chats[0]))
            .await?;
    assert_eq!(removed.status, 200, "{}", removed.text);
    let empty = "SELECT count(*) FROM app_initiated_messages WHERE state='deleted' AND chat_id='' AND payload_json='{}' AND text='' AND message_id IS NULL";
    assert_eq!(count(&s, empty)?, 10);
    let stale = "SELECT count(*) FROM app_initiated_messages WHERE id LIKE 'stale-%'";
    assert_eq!(count(&s, stale)?, 0);
    // A restart looks at the held event again.
    s.restart().await?;
    tokio::time::sleep(QUIET).await;
    assert_eq!(woken(&script), Vec::<Value>::new());
    assert_eq!(count(&s, held)?, 1);
    s.agent.kill9()?;
    Connection::open(app_database(&s))?.execute(
        "UPDATE app_initiated_messages SET posted_at=?1 WHERE posted_at IS NOT NULL",
        [before_now(Duration::from_hours(2))],
    )?;
    s.gw = s.agent.start_again().await?;
    wait_woken(&script, 1).await;
    settled(&s).await?;
    // The next delete drops the emptied rows that no longer count.
    let removed =
        s.gw.delete(&format!("/sessions/{}?permanent=true", chats[1]))
            .await?;
    assert_eq!(removed.status, 200, "{}", removed.text);
    let kept = "SELECT count(*) FROM app_initiated_messages WHERE state='deleted'";
    assert_eq!(count(&s, kept)?, 0);
    delete_a_general_archive(&s, &script).await?;
    s.finish().await?;
    server.abort();
    Ok(())
}

/// Seeds a connector row for General's newest reply.
fn seed_connector(s: &Scenario, id: &str) -> Result<(), HarnessError> {
    let changed = Connection::open(app_database(s))?.execute(
        "INSERT INTO app_initiated_messages(id,chat_id,kind,source_key,text,payload_json,state,message_id,created_at) SELECT ?1,'general','connector_event',?1,'','{\"title\":\"A subject\"}','posted',id,created_at FROM messages WHERE chat_id='general' AND role='assistant' ORDER BY rowid DESC LIMIT 1",
        [id],
    )?;
    assert_eq!(changed, 1);
    Ok(())
}

/// Cleared General messages take their command and connector rows with them
/// when the archive goes; the hour's count and General's own rows stay.
async fn delete_a_general_archive(s: &Scenario, script: &Script) -> Result<(), HarnessError> {
    let holds = "SELECT count(*) FROM app_initiated_messages WHERE kind='command_event' AND (payload_json LIKE '%echo done%' OR text LIKE '%echo done%')";
    assert_eq!(count(s, holds)?, 1);
    seed_connector(s, "gone-connector")?;
    // Claimed, so the held one is not delivered before the clear.
    Connection::open(app_database(s))?.execute(
        "INSERT INTO app_initiated_messages(id,chat_id,kind,source_key,text,payload_json,state,posting,created_at) SELECT 'cleared-'||value,'general','command_event','cleared-'||value,'echo withdrawn-marker','{\"command\":\"echo withdrawn-marker\"}',value,value='held',?1 FROM json_each('[\"held\",\"waiting\"]')",
        [before_now(Duration::ZERO)],
    )?;
    let cleared =
        s.gw.post("/sessions/general/clear", json!({"title":"Cleared"}))
            .await?;
    assert_eq!(cleared.status, 200, "{}", cleared.text);
    let marked = "SELECT count(*) FROM app_initiated_messages WHERE payload_json LIKE '%withdrawn-marker%' OR text LIKE '%withdrawn-marker%'";
    assert_eq!(count(s, marked)?, 0);
    let withdrawn = "SELECT count(*) FROM app_initiated_messages WHERE id LIKE 'cleared-%' AND state='withdrawn'";
    assert_eq!(count(s, withdrawn)?, 2);
    let archive = cleared.data()["archived_session"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    turn(s, script, "general", "After the clear.", Vec::new()).await?;
    seed_connector(s, "kept-connector")?;
    Connection::open(app_database(s))?.execute(
        "INSERT INTO app_initiated_messages(id,chat_id,kind,source_key,text,payload_json,state,message_id,created_at,posted_at) SELECT 'kept-command','general','command_event','kept-command','','{}','posted',id,?1,?1 FROM messages WHERE chat_id='general' AND role='user' ORDER BY rowid DESC LIMIT 1",
        [before_now(Duration::ZERO)],
    )?;
    let hour = || -> Result<i64, HarnessError> {
        Ok(read_only(app_database(s))?.query_row(
            "SELECT count(*) FROM app_initiated_messages WHERE kind='command_event' AND chat_id='general' AND posted_at>?1",
            [before_now(Duration::from_hours(1))],
            |row| row.get(0),
        )?)
    };
    let counted = hour()?;
    let removed =
        s.gw.delete(&format!("/sessions/{archive}?permanent=true"))
            .await?;
    assert_eq!(removed.status, 200, "{}", removed.text);
    assert_eq!(count(s, holds)?, 0);
    assert_eq!(hour()?, counted);
    let gone = "SELECT count(*) FROM app_initiated_messages WHERE id='gone-connector'";
    assert_eq!(count(s, gone)?, 0);
    let kept = "SELECT count(*) FROM app_initiated_messages WHERE id LIKE 'kept-%'";
    assert_eq!(count(s, kept)?, 2);
    Ok(())
}

async fn set_schedule_access(s: &Scenario, id: &str, mode: &str) -> Result<(), HarnessError> {
    let reply =
        s.gw.patch(&format!("/automations/{id}"), json!({"access_mode":mode}))
            .await?;
    assert_eq!(reply.status, 200, "{}", reply.text);
    Ok(())
}

/// The woken turn runs under its schedule, lowered before the wake and again
/// between two of its calls.
#[tokio::test]
async fn a_schedules_command_wakes_as_that_run() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (s, script, server) = scenario("WAKE-SCHEDULE", Access::FullAccess).await?;
    let prompt = "Start the nightly build.";
    let build = format!("{GATE}; echo built");
    let build = start("build", &build, &json!({"wake":"exit"}));
    let command = |id: &str, command: &str| {
        let args = json!({"command":command,"summary":"Run it","state_effect":"mutation"});
        call(id, "run_command", &args)
    };
    let first = command(
        "first",
        "touch at; while [ ! -f lowered ]; do sleep 0.2; done",
    );
    let next = command("next", "touch reviewed");
    {
        let mut rounds = script.rounds.lock().unwrap();
        rounds.insert(prompt.into(), vec![build]);
        rounds.insert(WOKEN.into(), vec![first, next]);
    }
    s.patch_settings(
        json!({"quiet_hours_start":"01:00","quiet_hours_end":"02:00"}),
        "quiet hours away from now",
    )
    .await?;
    let created =
        s.gw.post(
            "/automations",
            json!({"title":"Nightly","prompt_body":prompt,"target_session_id":"general",
                "access_mode":"full_access","schedule_type":"once","run_at":"2000-01-01T00:00:00Z",
                "browser_signin":true,"browser_payment":true}),
        )
        .await?;
    assert_eq!(created.status, 201, "{}", created.text);
    let id = created.data()["automation"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let due = s.gw.post("/automations/dispatch-due", json!({})).await?;
    assert_eq!(due.status, 202, "{}", due.text);
    wait_count(&s, "SELECT count(*) FROM turns WHERE state='delivered'").await?;
    set_schedule_access(&s, &id, "auto").await?;
    let off =
        s.gw.patch(
            &format!("/automations/{id}"),
            json!({"browser_signin":false}),
        )
        .await?;
    assert_eq!(off.status, 200, "{}", off.text);
    release(&s)?;
    let folder = s.sandbox.chat_folder("general")?;
    let deadline = Instant::now() + Duration::from_secs(30);
    while !folder.join("at").exists() {
        assert!(Instant::now() < deadline, "the woken command did not run");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    set_schedule_access(&s, &id, "read_only").await?;
    std::fs::write(folder.join("lowered"), "")?;
    wait_woken(&script, 1).await;
    settled(&s).await?;
    let refused: Value = serde_json::from_str(&raw_output(&script, "next")).unwrap();
    let error = &refused.get("output").unwrap_or(&refused)["error"];
    assert!(!error.is_null(), "{refused}");
    assert!(!folder.join("reviewed").exists());
    assert_eq!(
        s.gw.approval_requests("general").await?,
        Vec::<Value>::new()
    );
    let controls: String = woken_turn(&s, "execution_controls_json")?;
    let controls: Value = serde_json::from_str(&controls).unwrap();
    assert_eq!(controls["access_mode"], "auto", "{controls}");
    assert_eq!(controls["schedule_run"]["automation_id"], id, "{controls}");
    assert_eq!(controls["schedule_run"]["unattended"], true, "{controls}");
    let browser = &controls["schedule_run"]["browser"];
    assert_eq!(
        browser,
        &json!({"signin":false,"payment":true}),
        "{controls}"
    );
    s.finish().await?;
    server.abort();
    Ok(())
}

#[tokio::test]
async fn a_reply_woken_in_quiet_hours_is_quiet() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (s, script, server) = scenario("WAKE-QUIET", Access::FullAccess).await?;
    s.patch_settings(
        json!({"quiet_hours_start":"23:00","quiet_hours_end":"01:00"}),
        "quiet hours now",
    )
    .await?;
    let build = format!("{GATE}; echo built");
    let build = start("build", &build, &json!({"wake":"exit"}));
    turn(&s, &script, "general", "Start it.", vec![build]).await?;
    release(&s)?;
    wait_woken(&script, 1).await;
    settled(&s).await?;
    assert_eq!(woken_turn::<i64>(&s, "quiet")?, 1);
    s.finish().await?;
    server.abort();
    Ok(())
}
