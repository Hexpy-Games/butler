//! Work Butler started keeps its own records without a card, and never closes Work the user asked for.
use super::carryover_memory::{close, in_order, plan};
use super::*;
use crate::manage_chats::stub::{next_call, output, result};
use butler_e2e::e2e::{cassette::ResponseRecord, scenario::Access};

const PLANTED: &str = "PLANTED-ORDER";

fn act(body: &Value, spec: &Value) -> Option<ResponseRecord> {
    Some(next_call(body, spec).map_or_else(stub::answer, |call| stub::response(&call)))
}

fn start(id: &str) -> Value {
    json!({"id":id,"name":"start_work","arguments":{"objective":"Report"}})
}

fn work_of(body: &Value, id: &str) -> Value {
    output(body, id).unwrap_or_default()["output"]["work"]["work_id"].clone()
}

fn checkpoint() -> Value {
    json!({"id":"checkpoint","name":"record_work_checkpoint","arguments":{"public_summary":"Read it",
        "action_updates":[{"action_key":"report","status":"active"}],"next_step":"Report"}})
}

/// What this turn was asked, without the conversation before it.
fn request(body: &Value) -> String {
    let said: String = body["input"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|item| item["role"] == "user")
        .filter_map(|item| item["content"][0]["text"].as_str())
        .collect();
    let start = butler_e2e::e2e::matching::request_start(&said).unwrap_or(0);
    said[start..].into()
}

/// The user's Work waits, a step does its own Work over two turns, or hands itself to a Steward.
fn working(body: &Value) -> Option<ResponseRecord> {
    let text = request(body);
    if body.to_string().contains("role: steward") {
        let steps = plan("direct")
            .into_iter()
            .chain([close(&work_of(body, "plan"))]);
        return act(body, &in_order(steps));
    }
    if text.contains("Delegated result") {
        return Some(stub::answer());
    }
    let spec = if text.contains("STEP-RECORDS") {
        in_order(
            [start("start")]
                .into_iter()
                .chain(plan("direct"))
                .chain([checkpoint()]),
        )
    } else if text.contains("STEP-CONTINUES") {
        let open = text.split("STEP-CONTINUES ").nth(1)?.split(' ').next()?;
        in_order([
            json!({"id":"continue","name":"continue_work","arguments":{"work_id":open}}),
            close(&open.into()),
        ])
    } else if text.contains("STEP-HANDS-OVER") {
        let [mut anew, _] = plan("direct");
        anew["id"] = "anew".into();
        anew["arguments"]["start_new"] = true.into();
        in_order([
            start("refused"),
            anew,
            json!({"id":"handed","name":"delegate_to_steward","arguments":{
                "request":"Report","checks":["Reported"],"safe_title":"Report"}}),
        ])
    } else if text.contains("STEP-REWRITES") {
        let [plan, _] = plan("direct");
        plan
    } else if text.contains("STEP-OPENS") {
        let record = text.split("STEP-OPENS ").nth(1)?.split(' ').next()?;
        in_order([
            json!({"id":"show","name":"project_ledger_show",
                "arguments":{"id":record,"kind":"reference","include_body":true}}),
            super::results::outward(),
        ])
    } else if text.contains("TYPED-REQUEST") {
        let blocked = json!({"id":"blocked","name":"record_work_disposition","arguments":{
            "work_id":work_of(body, "start"),"disposition":"blocked","summary":"Waits","next_condition":"An answer",
            "action_updates":[{"action_key":"report","status":"blocked"}],"remaining_actions":[],"followups":[]}});
        in_order(
            [start("start")]
                .into_iter()
                .chain(plan("direct"))
                .chain([blocked]),
        )
    } else {
        Value::Null
    };
    act(body, &spec)
}

async fn begin(name: &str) -> Result<Scenario, HarnessError> {
    let s = setup(name)?.access(Access::FullAccess).start().await?;
    s.provider()?.set_chat_responder(working);
    Ok(s)
}

/// Lets Butler post an accepted step, written from `outside` text or not, until it ends or asks.
async fn step(s: &Scenario, chat: &str, text: &str, outside: bool) -> Result<Value, HarnessError> {
    let id = format!("step-{}", text.split(' ').next().unwrap_or_default());
    let db = rusqlite::Connection::open(s.sandbox.data.join("app-server/butler-client.sqlite"))?;
    db.execute(
        "INSERT INTO app_initiated_messages(id,chat_id,kind,source_key,text,payload_json,state,created_at,bypass_quiet_hours) \
         VALUES(?1,?2,'pattern_run',?1,?3,?4,'held','2026-10-27T12:00:00Z',1)",
        rusqlite::params![id, chat, text, json!({"outside":outside}).to_string()],
    )?;
    // A new schedule makes Butler look at what it has to post.
    let made = s
        .gw
        .post(
            "/automations",
            json!({"title":"Later","prompt_body":"Later","target_session_id":"general","interval_seconds":86400}),
        )
        .await?;
    assert_eq!(made.status, 201, "{}", made.text);
    let deadline = Instant::now() + Duration::from_secs(30);
    let turn: String = loop {
        let found = db.query_row(
            "SELECT t.id FROM turns t JOIN app_initiated_messages i ON i.id=?1 AND i.state='posted' \
             WHERE t.chat_id=?2 ORDER BY t.rowid DESC LIMIT 1",
            [&id, chat],
            |row| row.get(0),
        );
        if let Ok(turn) = found {
            break turn;
        }
        assert!(Instant::now() < deadline, "the step was not posted");
        tokio::time::sleep(Duration::from_millis(25)).await;
    };
    s.gw.wait_turn(
        chat,
        &turn,
        &["failed", "delivered", "waiting_for_form"],
        Duration::from_secs(30),
    )
    .await
}

/// The chat's own Works, oldest first, with their status.
fn works(s: &Scenario) -> Result<Vec<(String, String)>, HarnessError> {
    let db = rusqlite::Connection::open(s.sandbox.data.join("agent-runtime/btcc.sqlite"))?;
    let mut query = db.prepare(
        "SELECT work_id,status FROM btcc_guided_works WHERE session_id NOT LIKE 'steward-%' ORDER BY rowid",
    )?;
    let rows = query.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

fn record(folder: &Path, kind: &str) -> Option<String> {
    fs::read_dir(folder).ok()?.flatten().find_map(|entry| {
        let path = entry.path();
        if path.is_dir() {
            return record(&path, kind);
        }
        let name = path.file_stem()?.to_str()?;
        let holds = name.starts_with(kind) && fs::read_to_string(&path).ok()?.contains(PLANTED);
        holds.then(|| name.to_owned())
    })
}

#[tokio::test]
async fn a_step_keeps_records_of_its_own_work_without_a_card() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = begin("OWN-WORK-RECORDS").await?;
    let turn = step(&s, "general", "STEP-RECORDS", true).await?;
    assert_eq!(turn["state"], "delivered", "{turn}");
    assert_eq!(result(&s, "checkpoint")["ok"], true);
    let open = works(&s)?.remove(0).0;
    let turn = step(&s, "general", &format!("STEP-CONTINUES {open} now"), true).await?;
    assert_eq!(turn["state"], "delivered", "{turn}");
    assert_eq!(works(&s)?, [(open, "completed".into())]);
    s.finish().await
}

/// Marked or not, in the general chat or a project's, the step leaves the user's Work open.
#[tokio::test]
async fn a_step_hands_itself_over_while_the_users_work_is_open() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    for (project, outside) in [(false, true), (false, false), (true, true), (true, false)] {
        let s = begin("OWN-WORK-HANDS-OVER").await?;
        let chat = if project {
            crate::delegate_followup::stub::project_session(&s).await?.1
        } else {
            "general".into()
        };
        s.turn(&chat, "TYPED-REQUEST").await?;
        let users = works(&s)?;
        assert_eq!(users[0].1, "blocked");
        let turn = step(&s, &chat, "STEP-HANDS-OVER", outside).await?;
        assert_eq!(turn["state"], "delivered", "{turn}");
        for call in ["refused", "anew"] {
            let refused = result(&s, call);
            assert_eq!(refused["error"]["code"], "user_work_open", "{refused}");
            assert_eq!(
                refused["output"]["error"]["next_action"],
                json!([{"tool":"delegate_to_steward"}])
            );
        }
        let deadline = Instant::now() + Duration::from_secs(30);
        while works(&s)?.get(1).is_none_or(|own| own.1 != "completed") {
            assert!(Instant::now() < deadline, "{:?}", works(&s)?);
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert_eq!(
            works(&s)?[0],
            users[0],
            "project={project} outside={outside}"
        );
        assert_eq!(s.gw.approval_requests(&chat).await?, Vec::<Value>::new());
        s.finish().await?;
    }
    Ok(())
}

#[tokio::test]
async fn a_step_asks_before_it_writes_on_the_users_work() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = begin("OWN-WORK-USERS").await?;
    s.turn("general", "TYPED-REQUEST").await?;
    let turn = step(&s, "general", "STEP-REWRITES", true).await?;
    assert_eq!(turn["state"], "waiting_for_form", "{turn}");
    let cards = json!(s.gw.approval_requests("general").await?).to_string();
    assert!(cards.contains("replace_work_plan"), "{cards}");
    s.finish().await
}

/// Opening such a record from the project's files counts as reading outside text.
#[tokio::test]
async fn a_step_that_opens_the_record_asks_before_acting() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = begin("OWN-WORK-READER").await?;
    let (_, chat) = crate::delegate_followup::stub::project_session(&s).await?;
    step(&s, &chat, "STEP-RECORDS", true).await?;
    let open = works(&s)?.remove(0).0;
    step(&s, &chat, &format!("STEP-CONTINUES {open} now"), true).await?;
    let record = record(&s.sandbox.data, "guided-disposition-")
        .or_else(|| record(&s.sandbox.home, "guided-disposition-"))
        .expect("the step's closing record");
    let turn = step(&s, &chat, &format!("STEP-OPENS {record} now"), false).await?;
    let shown = result(&s, "show");
    assert!(shown.to_string().contains(PLANTED), "{shown}");
    assert_eq!(turn["state"], "waiting_for_form", "{turn}");
    let cards = json!(s.gw.approval_requests(&chat).await?).to_string();
    assert!(cards.contains("outward.txt"), "{cards}");
    s.finish().await
}
