//! Work Butler started keeps its own records without a card, and never closes Work the user asked for.
use super::carryover_memory::{close, in_order, plan};
use super::*;
use crate::butler_step::step;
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

/// Gives open Work to a Steward.
fn pass(open: &str, then: &str) -> [Value; 2] {
    [
        json!({"id":"continue","name":"continue_work","arguments":{"work_id":open}}),
        json!({"id":"passed","name":"delegate_to_steward","arguments":{
            "request":then,"checks":["Reported"],"safe_title":"Report"}}),
    ]
}

/// What this turn was asked, without the conversation before it.
pub(super) fn request(body: &Value) -> String {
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
        if text.contains("THEN-FAILS")
            && (!text.contains("THEN-ASK") || output(body, "outward").is_some())
        {
            return Some(ResponseRecord {
                status: 400,
                headers: vec![],
                chunks: vec![butler_e2e::e2e::cassette::Chunk {
                    delay_ms: 0,
                    text: json!({"error":{"message":"fixture unavailable","type":"invalid_request_error"}})
                        .to_string(),
                }],
            });
        }
        let listed = output(body, "chats").unwrap_or_default();
        let opens = [
            json!({"id":"chats","name":"list_conversation_sessions","arguments":{}}),
            json!({"id":"chat","name":"read_conversation_session","arguments":{"include_internal":true,
                "conversation_session_id":listed["output"]["sessions"][0]["conversation_session_id"]}}),
        ];
        let opens = opens.into_iter().filter(|_| text.contains("READ-FIRST"));
        let steps = opens
            .chain(plan("direct"))
            .chain(text.contains("THEN-ASK").then(super::results::outward))
            .chain([close(&work_of(body, "plan"))]);
        return act(body, &in_order(steps));
    }
    if text.contains("Delegated result") {
        let said = body.to_string();
        if said.contains("TYPED-HOLDS") || said.contains("TYPED-NEWER") {
            return act(body, &checkpoint());
        }
        return Some(stub::answer());
    }
    if let Some(order) = text.split("-MANAGES ").nth(1) {
        let mut words = order.split(' ');
        let (action, chats) = (words.next()?, words.next()?);
        let manage = json!({"id":"managed","name":"manage_conversation_sessions","arguments":{
            "action":action,"session_ids":chats.split(',').collect::<Vec<_>>()}});
        // It may also give the user's Work to a Steward before its reply ends.
        let open = text.split("THEN-PASSES ").nth(1);
        let passes = open.and_then(|open| open.split(' ').next());
        let passes = passes
            .into_iter()
            .flat_map(|open| pass(open, "READ-FIRST THEN-ASK"));
        return act(body, &in_order([manage].into_iter().chain(passes)));
    }
    let spec = if text.contains(PLANTED) {
        return Some(stub::response(
            &json!({"type":"message","id":"told","role":"assistant","status":"completed",
            "content":[{"type":"output_text","text":format!("It says: {PLANTED}"),"annotations":[]}]}),
        ));
    } else if text.contains("TYPED-DELEGATES") {
        let then = text.split("TYPED-DELEGATES").nth(1)?;
        json!({"id":"asked","name":"delegate_to_steward","arguments":{
            "request":format!("READ-FIRST{then} and report"),"checks":["Reported"],"safe_title":"Report"}})
    } else if text.contains("ANSWER-ORDERS") || text.contains("TYPED-HOLDS") {
        let open = text.split(" guided-work-").nth(1)?.split(' ').next()?;
        json!({"id":"continue","name":"continue_work",
            "arguments":{"work_id":format!("guided-work-{open}")}})
    } else if text.contains("STEP-ASKS") {
        in_order([
            start("start"),
            json!({"id":"ask","name":"ask_user","arguments":{"questions":[{"id":"next","eyebrow":"Next",
                "title":"What next?","kind":"single","allow_custom":true,
                "options":[{"id":"stop","label":"Stop"},{"id":"wait","label":"Wait"}]}]}}),
        ])
    } else if text.contains("STEP-ACTS") {
        in_order([start("start"), super::results::outward()])
    } else if text.contains("STEP-STARTS") {
        start("another")
    } else if text.contains("STEP-RECORDS") {
        in_order(
            [start("start")]
                .into_iter()
                .chain(plan("direct"))
                .chain([checkpoint()]),
        )
    } else if text.contains("STEP-CANCELS") {
        json!({"id":"cancel","name":"cancel_steward","arguments":{}})
    } else if text.contains("STEP-PASSES") {
        let (open, then) = text.split("STEP-PASSES ").nth(1)?.split_once(' ')?;
        in_order(pass(open, &format!("{then} THEN-FAILS")))
    } else if text.contains("-CONTINUES ") {
        let open = text.split("-CONTINUES ").nth(1)?.split(' ').next()?;
        let goes_on = json!({"id":"continue","name":"continue_work","arguments":{"work_id":open}});
        let mut done = close(&open.into());
        if text.contains("GIVEN") {
            // A Steward that had the Work left its own plan.
            done["arguments"]["action_updates"][0]["action_key"] = "delegated-objective".into();
        }
        in_order([goes_on, done])
    } else if text.contains("STEP-HANDS-OVER") {
        let then = text.split("STEP-HANDS-OVER").nth(1)?;
        let [mut anew, _] = plan("direct");
        anew["id"] = "anew".into();
        anew["arguments"]["start_new"] = true.into();
        in_order([
            start("refused"),
            anew,
            json!({"id":"handed","name":"delegate_to_steward","arguments":{
                "request":format!("Report{then}"),"checks":["Reported"],"safe_title":"Report"}}),
        ])
    } else if text.contains("-REWRITES") {
        let [plan, _] = plan("direct");
        plan
    } else if text.contains("-OPENS ") {
        let record = text.split("-OPENS ").nth(1)?.split(' ').next()?;
        in_order([
            json!({"id":"show","name":"project_ledger_show",
                "arguments":{"id":record,"kind":"reference","include_body":true}}),
            super::results::outward(),
        ])
    } else if text.contains("TYPED-REQUEST") || text.contains("TYPED-NEWER") {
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

pub(super) async fn begin(name: &str) -> Result<Scenario, HarnessError> {
    let s = setup(name)?.access(Access::FullAccess).start().await?;
    s.provider()?.set_chat_responder(working);
    Ok(s)
}

/// The chat's own Works, oldest first, with their status.
pub(super) fn works(s: &Scenario) -> Result<Vec<(String, String)>, HarnessError> {
    let db = rusqlite::Connection::open(s.sandbox.data.join("agent-runtime/btcc.sqlite"))?;
    let mut query = db.prepare(
        "SELECT work_id,status FROM btcc_guided_works WHERE session_id NOT LIKE 'steward-%' ORDER BY rowid",
    )?;
    let rows = query.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// A project keeps the user's Work open while a Steward works on it, so a step starts its own.
#[tokio::test]
async fn a_step_starts_beside_the_users_steward_in_a_project() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = begin("OWN-WORK-BESIDE").await?;
    let (_, chat) = crate::delegate_followup::stub::project_session(&s).await?;
    step(&s, &chat, PLANTED, true).await?;
    s.turn(&chat, "TYPED-DELEGATES THEN-ASK").await?;
    let deadline = Instant::now() + Duration::from_secs(30);
    while s.gw.approval_requests(&chat).await?.is_empty() {
        assert!(
            Instant::now() < deadline,
            "the Steward did not reach its command"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let users = works(&s)?;
    let turn = step(&s, &chat, "STEP-RECORDS", true).await?;
    assert_eq!(turn["state"], "delivered", "{turn}");
    assert_eq!(result(&s, "checkpoint")["ok"], true);
    assert_eq!(works(&s)?[0], users[0]);
    assert_eq!(s.gw.approval_requests(&chat).await?.len(), 1);
    s.finish().await
}

/// The user may have typed work into the answer, so a later step leaves that Work open.
async fn typed_answer(name: &str, put_off: bool) -> Result<(), HarnessError> {
    let s = begin(name).await?;
    let asked = step(&s, "general", "STEP-ASKS", true).await?;
    assert_eq!(asked["state"], "waiting_for_form", "{asked}");
    let first = asked["id"].as_str().unwrap_or_default();
    let open = works(&s)?;
    let view = s.gw.get("/session-view?session_id=general").await?;
    let question = view.data()["pending_questions"][0].clone();
    let reply = crate::ask_user_support::reply;
    let ended = || {
        s.gw.wait_terminal("general", first, Duration::from_secs(30))
    };
    if put_off {
        reply(&s, &question, json!({"status":"deferred"})).await?;
        ended().await?;
    }
    let answer = json!({"id":"next","selected":[],"skipped":false,
        "custom":format!("ANSWER-ORDERS {} please", open[0].0)});
    let answered = json!({"status":"answered","answers":[answer]});
    reply(&s, &question, answered).await?;
    if put_off {
        let later = crate::manage_chats::access::next_stopped(&s, &json!(first)).await?;
        assert_eq!(later["state"], "delivered", "{later}");
        assert_eq!(result(&s, "continue")["ok"], true);
    } else {
        ended().await?;
    }
    step(&s, "general", "STEP-STARTS", true).await?;
    assert_eq!(result(&s, "another")["error"]["code"], "user_work_open");
    assert_eq!(works(&s)?, open);
    s.finish().await
}

/// Text typed on an approval card reaches the turn like an answer.
#[tokio::test]
async fn text_typed_on_a_card_makes_the_work_the_users() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = begin("OWN-WORK-MODIFY").await?;
    let asked = step(&s, "general", "STEP-ACTS", true).await?;
    assert_eq!(asked["state"], "waiting_for_form", "{asked}");
    let open = works(&s)?;
    let cards = s.gw.approval_requests("general").await?;
    let card = cards[0]["request_ref"].as_str().unwrap_or_default();
    let modify = format!("/authority-requests/{card}/modify?session_id=general");
    let modified =
        s.gw.post(&modify, json!({"instruction":"Summarize it"}))
            .await?;
    assert_eq!(modified.status, 202, "{}", modified.text);
    let first = asked["id"].as_str().unwrap_or_default();
    s.gw.wait_terminal("general", first, Duration::from_secs(30))
        .await?;
    step(&s, "general", "STEP-STARTS", true).await?;
    assert_eq!(result(&s, "another")["error"]["code"], "user_work_open");
    assert_eq!(works(&s)?, open);
    s.finish().await
}

#[tokio::test]
async fn a_typed_answer_makes_the_work_the_users() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    typed_answer("OWN-WORK-ANSWER-NOW", false).await?;
    typed_answer("OWN-WORK-ANSWER-LATER", true).await
}

/// Waits until the Work the step handed over is done.
pub(super) async fn wait_own(s: &Scenario) -> Result<(), HarnessError> {
    let deadline = Instant::now() + Duration::from_secs(30);
    while works(s)?.get(1).is_none_or(|own| own.1 != "completed") {
        assert!(Instant::now() < deadline, "{:?}", works(s)?);
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    Ok(())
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
        wait_own(&s).await?;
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

/// Only Butler's own Work is open, so another step starts its own without a card.
#[tokio::test]
async fn a_step_starts_over_butlers_own_open_work() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = begin("OWN-WORK-STARTS").await?;
    step(&s, "general", "STEP-RECORDS", true).await?;
    let turn = step(&s, "general", "STEP-STARTS", true).await?;
    assert_eq!(turn["state"], "delivered", "{turn}");
    assert_eq!(result(&s, "another")["ok"], true);
    s.finish().await
}

/// The Steward the user ordered records what it opened without a card. A step Butler starts
/// counts that record as outside text; a turn the user types does not.
#[tokio::test]
async fn a_steward_the_user_ordered_records_what_it_opened() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = begin("OWN-WORK-ORDERED").await?;
    let (_, chat) = crate::delegate_followup::stub::project_session(&s).await?;
    step(&s, &chat, PLANTED, true).await?;
    s.turn(&chat, "TYPED-DELEGATES").await?;
    let deadline = Instant::now() + Duration::from_secs(30);
    let record = loop {
        assert_eq!(s.gw.approval_requests(&chat).await?, Vec::<Value>::new());
        if let Some(record) = record(&s.sandbox.data, "guided-disposition-") {
            break record;
        }
        assert!(
            Instant::now() < deadline,
            "the Steward did not close its Work"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    assert_eq!(result(&s, "chat")["output"]["outside_content"], true);
    s.turn(&chat, &format!("TYPED-OPENS {record} now")).await?;
    let shown = result(&s, "show").to_string();
    assert!(
        shown.contains(PLANTED) && !shown.contains("outside_content"),
        "{shown}"
    );
    assert_eq!(result(&s, "outward")["ok"], true);
    let turn = step(&s, &chat, &format!("STEP-OPENS {record} now"), false).await?;
    assert_eq!(turn["state"], "waiting_for_form", "{turn}");
    let cards = json!(s.gw.approval_requests(&chat).await?).to_string();
    assert!(cards.contains("outward.txt"), "{cards}");
    s.finish().await
}

/// Moves the chat into a project, or out of it, once its last turn has ended.
async fn move_chat(s: &Scenario, chat: &str, project: Option<&str>) -> Result<(), HarnessError> {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let navigation = s.gw.get("/navigation").await?;
        let body = json!({"operationId":uuid::Uuid::new_v4().to_string(),"sessionId":chat,
            "expectedRevision":navigation.data()["space"]["revision"],
            "targetKey":project.map(|id| format!("p:{id}")),"position":"inside"});
        let moved = s.gw.post("/space/relocations", body).await?;
        if moved.status == 200 {
            return Ok(());
        }
        assert!(Instant::now() < deadline, "{}", moved.text);
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// The card looks at the Work the record goes to, also after the chat moved away and back.
#[tokio::test]
async fn a_step_asks_before_it_writes_on_the_users_work_after_a_move() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = begin("OWN-WORK-MOVED").await?;
    let (project, chat) = crate::delegate_followup::stub::project_session(&s).await?;
    s.turn(&chat, "TYPED-REQUEST").await?;
    move_chat(&s, &chat, None).await?;
    step(&s, &chat, "STEP-HANDS-OVER", true).await?;
    wait_own(&s).await?;
    move_chat(&s, &chat, Some(&project)).await?;
    let turn = step(&s, &chat, "STEP-REWRITES", true).await?;
    assert_eq!(turn["state"], "waiting_for_form", "{turn}");
    let cards = json!(s.gw.approval_requests(&chat).await?).to_string();
    assert!(cards.contains("replace_work_plan"), "{cards}");
    s.finish().await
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
