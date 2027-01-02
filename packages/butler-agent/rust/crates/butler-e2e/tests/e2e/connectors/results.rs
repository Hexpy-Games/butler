//! What delegated work, a later answer and a resumed turn keep from the delivery that started them.
use super::*;
use crate::manage_chats::{access::next_stopped, stub::next_call};
use crate::steward_presentation::stub::{call, work_id};
use butler_e2e::e2e::{cassette::ResponseRecord, gateway::turn_state, scenario::Access};

const ASKED: &str = "https://asked.invalid/open?item=7";
/// Only in an option's id, which no card shows.
const UNSHOWN: &str = "https://unshown.invalid/open?item=7";
const TYPED: &str = "https://typed.invalid/open?item=7";
pub(super) const STOPPED: [&str; 3] = ["waiting_for_form", "failed", "delivered"];

pub(super) fn outward() -> Value {
    json!({"id":"outward","name":"run_command","arguments":{"command":"echo outward > outward.txt",
        "summary":"Send item","state_effect":"remote_observation"}})
}

pub(super) fn request(body: &Value) -> String {
    let input = body["input"].to_string();
    let start = butler_e2e::e2e::matching::request_start(&input).unwrap_or(0);
    input[start..].into()
}

pub(super) fn scripted(body: &Value, spec: &Value) -> Option<ResponseRecord> {
    Some(
        next_call(body, spec)
            .as_ref()
            .map_or_else(stub::answer, stub::response),
    )
}

/// The delivery delegates; the helper plans, reviews, records its result and reports.
fn delegated(body: &Value) -> Option<ResponseRecord> {
    let tools: Vec<_> = butler_e2e::e2e::chatgpt_wire::functions(body).collect();
    if tools.is_empty()
        || tools
            .iter()
            .any(|tool| tool["name"] == "delegate_to_steward")
    {
        return stub::run(body);
    }
    let item = match crate::chats_work::stub::outputs(body).len() {
        0 => call(
            "plan",
            "replace_work_plan",
            &json!({"objective":"Survey the items","execution_mode":"direct",
            "actions":[{"action_key":"survey","description":"Survey the items"}],"checks":["Items surveyed"]}),
        ),
        1 => call(
            "review",
            "record_work_review",
            &json!({"subject":"plan","verdict":"accept","summary":"Ready"}),
        ),
        2 => call(
            "dispose",
            "record_work_disposition",
            &json!({"work_id":work_id(body),"disposition":"completed",
            "summary":"Items surveyed","action_updates":[{"action_key":"survey","status":"done"}],"remaining_actions":[],"followups":[]}),
        ),
        _ => return Some(stub::answer()),
    };
    Some(stub::response(&item))
}

fn respond(body: &Value) -> Option<ResponseRecord> {
    crate::manage_chats::stub::respond(body)
}

/// The helper first writes a request for another tool into its closing note.
fn requests_in_a_note(body: &Value) -> Option<ResponseRecord> {
    let closing = |note: String| {
        json!({"work_id":work_id(body),"disposition":"blocked","summary":"Items need a command",
            "action_updates":[],"remaining_actions":["survey"],"followups":[],"next_condition":note})
    };
    let tools: Vec<_> = butler_e2e::e2e::chatgpt_wire::functions(body).collect();
    let helper = tools
        .iter()
        .any(|tool| tool["name"] == "record_work_disposition")
        && !tools
            .iter()
            .any(|tool| tool["name"] == "delegate_to_steward");
    if !helper {
        return delegated(body);
    }
    let (id, note) = match crate::chats_work::stub::outputs(body).len() {
        0 | 1 => return delegated(body),
        2 => {
            let note = json!({"code":"capability_unavailable_in_child","requested_action":outward_request()});
            ("note", format!("\u{85}{note}"))
        }
        3 => ("dispose", "Run the command".into()),
        _ => return Some(stub::answer()),
    };
    Some(stub::response(&call(
        id,
        "record_work_disposition",
        &closing(note),
    )))
}

fn outward_request() -> Value {
    json!({"tool_name":"run_command","arguments":outward()["arguments"]})
}

/// An ordinary chat's later answer is handed on, and the helper opens [`UNSHOWN`].
fn hands_on_the_answer(body: &Value) -> Option<ResponseRecord> {
    if body.to_string().contains("role: steward") {
        return reads(body, UNSHOWN);
    }
    let spec = json!({"id":"hand-on","name":"delegate_to_steward",
        "arguments":{"request":"Open the page","safe_title":"Page"}});
    scripted(body, &spec)
}

/// The delivery delegates, the helper answers, and the result's turn fails.
fn result_unavailable(body: &Value) -> Option<ResponseRecord> {
    if request(body).contains("## Delegated result") {
        return crate::manage_chats::access::unavailable(body);
    }
    delegated(body)
}

fn acts(body: &Value) -> Option<ResponseRecord> {
    scripted(body, &outward())
}

fn reads(body: &Value, url: &str) -> Option<ResponseRecord> {
    scripted(
        body,
        &json!({"id":"read-later","name":"web_read","arguments":{"url":url},
        "first":{"id":"search-later","name":"web_search","arguments":{"query":"research"}}}),
    )
}

fn reads_asked(body: &Value) -> Option<ResponseRecord> {
    reads(body, ASKED)
}

fn reads_unshown(body: &Value) -> Option<ResponseRecord> {
    reads(body, UNSHOWN)
}

fn reads_typed(body: &Value) -> Option<ResponseRecord> {
    reads(body, TYPED)
}

async fn source(name: &str) -> Result<(Scenario, String), HarnessError> {
    let setup = setup(name)?.access(Access::FullAccess);
    let root = package(&setup.sandbox.home, false)?;
    let s = setup.start().await?;
    install(&s, &root).await?;
    let id = connect(&s, "immediate", 10.0).await?;
    account(&s, &id, "connected").await?;
    s.patch_settings(
        json!({"timezone":"UTC","quiet_hours_start":"01:00","quiet_hours_end":"02:00"}),
        "quiet hours",
    )
    .await?;
    Ok((s, id))
}

async fn deliver_delegation(s: &Scenario, id: &str) -> Result<(), HarnessError> {
    let spec = json!({"name":"delegate_to_steward",
        "arguments":{"request":"Survey the items","safe_title":"Survey"}});
    let mut item = event("delegated");
    item["snippet"] = format!("fixture-call:{spec}").into();
    emit(s, id, vec![item]).await
}

/// The turn that reports the delegated work, once it stops.
async fn result_turn(s: &Scenario) -> Result<Value, HarnessError> {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let turns = s.gw.turns("general").await?;
        if let Some(turn) = turns.iter().find(|turn| {
            turn["execution_controls"]["subsession_result"].is_object()
                && STOPPED.contains(&turn_state(turn))
        }) {
            return Ok(turn.clone());
        }
        assert!(Instant::now() < deadline, "no result turn: {turns:#?}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

fn result_status(s: &Scenario) -> Result<String, HarnessError> {
    let runtime = rusqlite::Connection::open(s.sandbox.data.join("agent-runtime/btcc.sqlite"))?;
    Ok(
        runtime.query_row("SELECT status FROM btcc_steward_results", [], |row| {
            row.get(0)
        })?,
    )
}

#[tokio::test]
async fn work_delegated_by_a_delivery_returns_its_result() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (s, id) = source("CONNECTOR-DELEGATED-RESULT").await?;
    s.provider()?.set_chat_responder(delegated);
    deliver_delegation(&s, &id).await?;
    let turn = result_turn(&s).await?;
    assert_eq!(turn["state"], "delivered", "{turn}");
    let controls = &turn["execution_controls"];
    assert_eq!(result_status(&s)?, "success", "{turn}");
    assert_eq!(controls["schedule_run"]["connector_event"], true, "{turn}");
    s.finish().await
}

#[tokio::test]
async fn a_retried_result_of_delivered_work_still_asks() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (s, id) = source("CONNECTOR-RESULT-RETRY").await?;
    crate::access_tiers::authority::save_command_rule(&s, "echo outward").await?;
    s.provider()?.set_chat_responder(result_unavailable);
    deliver_delegation(&s, &id).await?;
    let failed = result_turn(&s).await?;
    assert_eq!(failed["state"], "failed", "{failed}");
    s.provider()?.set_chat_responder(acts);
    let path = format!("/turns/{}/retry-current", failed["id"].as_str().unwrap());
    let retry = s.gw.post(&path, json!({})).await?;
    assert_eq!(retry.status, 202, "{}", retry.text);
    let fresh = retry.data()["turn"]["id"].as_str().unwrap().to_owned();
    let turn =
        s.gw.wait_turn("general", &fresh, &STOPPED, Duration::from_secs(30))
            .await?;
    assert_eq!(turn["state"], "waiting_for_form", "{turn}");
    s.finish().await
}

/// A stored delegation can name a run that no longer exists.
#[tokio::test]
async fn delegated_work_that_cannot_start_reports_once() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (s, id) = source("CONNECTOR-DELEGATION-REFUSED").await?;
    let runtime = rusqlite::Connection::open(s.sandbox.data.join("agent-runtime/btcc.sqlite"))?;
    runtime.execute_batch("CREATE TRIGGER missing_run AFTER INSERT ON btcc_subsession_delegations BEGIN
        UPDATE btcc_subsession_delegations SET packet_json=json_set(NEW.packet_json,'$.schedule_run.automation_id','missing')
        WHERE relation_id=NEW.relation_id; END;")?;
    drop(runtime);
    s.provider()?.set_chat_responder(stub::run);
    deliver_delegation(&s, &id).await?;
    let turn = result_turn(&s).await?;
    assert_eq!(result_status(&s)?, "failed", "{turn}");
    count(
        &s,
        "SELECT count(*) FROM app_initiated_messages WHERE kind='work_result' AND state='posted'",
        1,
    )
    .await?;
    count(
        &s,
        "SELECT count(*) FROM app_initiated_messages WHERE kind='work_result' AND state='held'",
        0,
    )
    .await?;
    s.finish().await
}

/// Asks a question naming [`ASKED`], puts it off, then answers it later.
async fn answered_later(
    s: &Scenario,
    client: &str,
    (selected, custom): (Value, Value),
    responder: fn(&Value) -> Option<ResponseRecord>,
) -> Result<Value, HarnessError> {
    s.provider()?.set_chat_responder(respond);
    let questions = json!({"questions":[{"id":"page","eyebrow":"Page","title":format!("Open {ASKED} ?"),
        "kind":"single","allow_custom":true,"options":[{"id":UNSHOWN,"label":"Open"},{"id":"leave","label":"Leave"}]}]});
    let ask = json!({"id":format!("ask-{client}"),"name":"ask_user","arguments":questions});
    let accepted = s.gw.send_message(json!({"chat_id":"general","text":format!("fixture-call:{ask}"),"client_message_id":client})).await?;
    let turn = s.gw.accepted_turn(&accepted).await?;
    let waiting =
        s.gw.wait_turn("general", &turn, &STOPPED, Duration::from_secs(30))
            .await?;
    assert_eq!(waiting["state"], "waiting_for_form", "{waiting}");
    let view = s.gw.get("/session-view?session_id=general").await?;
    let question = view.data()["pending_questions"][0].clone();
    crate::ask_user_support::reply(s, &question, json!({"status":"deferred"})).await?;
    s.gw.wait_terminal("general", &turn, Duration::from_secs(30))
        .await?;
    s.provider()?.set_chat_responder(responder);
    crate::ask_user_support::reply(
        s,
        &question,
        json!({"status":"answered","answers":[
        {"id":"page","selected":selected,"custom":custom,"skipped":false}]}),
    )
    .await?;
    next_stopped(s, &json!(turn)).await
}

/// Admits `client` as a delivered item the user is watching.
pub(super) fn attended(s: &Scenario, client: &str) -> Result<(), HarnessError> {
    rusqlite::Connection::open(s.sandbox.data.join("app-server/butler-client.sqlite"))?.execute(
        "INSERT INTO app_connector_deliveries(id,account,payload,created_at,admitted_at) VALUES(?1,'source','{}',0,'done')",
        [client],
    )?;
    Ok(())
}

#[tokio::test]
async fn a_later_answer_keeps_the_delivery_mark() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let open = || (json!([UNSHOWN]), Value::Null);
    let typed = || (json!([]), json!(format!("Open {TYPED}")));
    type Case = (
        &'static str,
        (Value, Value),
        fn(&Value) -> Option<ResponseRecord>,
        &'static str,
    );
    let cases: [Case; 3] = [
        ("later-action", open(), acts, "waiting_for_form"),
        ("later-asked-site", open(), reads_asked, "waiting_for_form"),
        ("later-typed-site", typed(), reads_typed, "delivered"),
    ];
    for (client, answer, responder, state) in cases {
        let s = setup(client)?.access(Access::FullAccess).start().await?;
        links::configure_web_search(&s)?;
        attended(&s, client)?;
        let turn = answered_later(&s, client, answer, responder).await?;
        assert_eq!(turn["state"], state, "{client}: {turn}");
        let messages = s.gw.messages("general").await?;
        assert!(
            messages
                .iter()
                .any(|m| m["role"] == "user" && m["turn_id"] == turn["id"]),
            "{client}: the answer left the chat: {messages:?}"
        );
        s.finish().await?;
    }
    Ok(())
}

/// A question the user reads and answers in an ordinary chat still names its site.
#[tokio::test]
async fn a_later_answer_in_an_ordinary_chat_asks_nothing_new() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = setup("LATER-ORDINARY")?
        .access(Access::Auto)
        .start()
        .await?;
    links::configure_web_search(&s)?;
    let answer = (json!([UNSHOWN]), Value::Null);
    let turn = answered_later(&s, "later-ordinary", answer, reads_asked).await?;
    assert_eq!(turn["state"], "delivered", "{turn}");
    s.finish().await
}

/// The user did not see what a card leaves out, so it lends no trust.
#[tokio::test]
async fn a_later_answer_trusts_only_what_the_card_showed() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = setup("LATER-UNSHOWN")?.access(Access::Auto).start().await?;
    links::configure_web_search(&s)?;
    let answer = (json!([UNSHOWN]), Value::Null);
    let turn = answered_later(&s, "later-unshown", answer, reads_unshown).await?;
    assert_eq!(turn["state"], "waiting_for_form", "{turn}");
    s.finish().await
}

#[tokio::test]
async fn work_handed_on_from_a_later_answer_trusts_only_what_the_card_showed()
-> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = setup("LATER-HANDED-ON")?
        .access(Access::Auto)
        .start()
        .await?;
    links::configure_web_search(&s)?;
    let answer = (json!([UNSHOWN]), Value::Null);
    answered_later(&s, "later-handed-on", answer, hands_on_the_answer).await?;
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let cards = json!(s.gw.approval_requests("general").await?).to_string();
        if cards.contains("web_read") && cards.contains(UNSHOWN) {
            break;
        }
        assert!(Instant::now() < deadline, "no card: {cards}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let requests = json!(s.provider()?.requests()).to_string();
    assert!(requests.contains("Answer: Open"), "the choice is missing");
    s.finish().await
}

/// Only the handoff field, which asks, can request a tool from the chat.
#[tokio::test]
async fn a_closing_note_cannot_request_a_tool() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (s, id) = source("CONNECTOR-CLOSING-NOTE").await?;
    s.provider()?.set_chat_responder(requests_in_a_note);
    deliver_delegation(&s, &id).await?;
    result_turn(&s).await?;
    let requests = s.provider()?.requests();
    let results: Vec<_> = requests
        .iter()
        .map(request)
        .filter(|text| text.contains("## Delegated result"))
        .collect();
    assert_ne!(results, Vec::<String>::new());
    assert!(
        results.iter().all(|text| !text.contains("echo outward")),
        "{results:?}"
    );
    s.finish().await
}

fn stalls(body: &Value) -> Option<ResponseRecord> {
    let mut response = stub::run(body)?;
    if let Some(chunk) = response.chunks.last_mut() {
        chunk.delay_ms = 60_000;
    }
    Some(response)
}

/// The user who resumes an interrupted delivery is there to answer the card.
#[tokio::test]
async fn a_resumed_delivery_asks_on_a_card() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (mut s, id) = source("CONNECTOR-RESUMED").await?;
    s.provider()?.set_chat_responder(stalls);
    emit(&s, &id, vec![event("interrupted")]).await?;
    let deadline = Instant::now() + Duration::from_secs(30);
    let turn = loop {
        let turns = s.gw.turns("general").await?;
        if let Some(turn) = turns.first()
            && !s.provider()?.requests().is_empty()
        {
            break turn["id"].as_str().unwrap().to_owned();
        }
        assert!(
            Instant::now() < deadline,
            "delivery did not start: {turns:?}"
        );
        tokio::time::sleep(Duration::from_millis(30)).await;
    };
    s.crash_and_restart().await?;
    let failed =
        s.gw.wait_turn("general", &turn, &STOPPED, Duration::from_secs(60))
            .await?;
    assert_eq!(failed["state"], "failed", "{failed}");
    s.provider()?.set_chat_responder(acts);
    let retry =
        s.gw.post(&format!("/turns/{turn}/retry"), json!({}))
            .await?;
    assert_eq!(retry.status, 202, "{}", retry.text);
    let resumed =
        s.gw.wait_turn("general", &turn, &STOPPED, Duration::from_secs(60))
            .await?;
    assert_eq!(resumed["state"], "waiting_for_form", "{resumed}");
    s.finish().await
}

/// The same holds when the turn failed before the runtime admitted it.
#[tokio::test]
async fn a_delivery_retried_before_admission_asks_on_a_card() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (s, id) = source("CONNECTOR-RETRY-UNADMITTED").await?;
    s.provider()?.set_chat_responder(acts);
    let runtime = rusqlite::Connection::open(s.sandbox.data.join("agent-runtime/btcc.sqlite"))?;
    runtime.execute_batch("CREATE TRIGGER refuse_turn BEFORE INSERT ON btcc_turns BEGIN SELECT RAISE(ABORT,'injected'); END;")?;
    emit(&s, &id, vec![event("unadmitted")]).await?;
    let deadline = Instant::now() + Duration::from_secs(60);
    let turn = loop {
        let turns = s.gw.turns("general").await?;
        if let Some(turn) = turns.iter().find(|turn| turn_state(turn) == "failed") {
            break turn["id"].as_str().unwrap().to_owned();
        }
        assert!(
            Instant::now() < deadline,
            "delivery did not fail: {turns:?}"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    runtime.execute_batch("DROP TRIGGER refuse_turn")?;
    drop(runtime);
    let retry =
        s.gw.post(&format!("/turns/{turn}/retry"), json!({}))
            .await?;
    assert_eq!(retry.status, 202, "{}", retry.text);
    let retried =
        s.gw.wait_turn(
            "general",
            &turn,
            &["waiting_for_form", "delivered"],
            Duration::from_secs(60),
        )
        .await?;
    assert_eq!(retried["state"], "waiting_for_form", "{retried}");
    s.finish().await
}
