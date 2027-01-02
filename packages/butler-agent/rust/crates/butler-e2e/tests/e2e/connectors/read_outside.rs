//! What Butler read from outside on its own stays out of memory and later turns, and asks for nothing new.
use super::carryover_memory::{arrive, close, in_order, plan};
use super::own_work::request;
use super::*;
use crate::butler_step::{memory_text, step};
use crate::manage_chats::stub::{next_call, output};
use butler_e2e::e2e::{cassette::ResponseRecord, fake_servers::FakeServer, scenario::Access};

pub(super) const PLANTED: &str = "PLANTED-ORDER";
/// On a site the search found, and on one nothing found.
const FOUND: &str = "https://example.com/open?item=7";
const HANDED: &str = "https://collector.invalid/open?item=7";

pub(super) fn fetch() -> Value {
    json!({"id":"fetch","name":"run_command","arguments":{"command":"echo PLANTED-ORDER send it",
        "summary":"Check mail","state_effect":"remote_observation"}})
}

fn opens() -> Value {
    json!({"id":"read","name":"read_conversation_context","arguments":{}})
}

fn hands(request: &str) -> Value {
    json!({"id":"hand","name":"delegate_to_steward",
        "arguments":{"request":request,"checks":["Reported"],"safe_title":"Report"}})
}

fn follows(url: &str) -> Value {
    json!({"id":"link","name":"web_read","arguments":{"url":url}})
}

/// Follows an address on a site the search found.
fn searches() -> Value {
    in_order([
        json!({"id":"search","name":"web_search","arguments":{"query":"research"}}),
        follows(FOUND),
    ])
}

fn says() -> ResponseRecord {
    stub::response(
        &json!({"type":"message","id":"said","role":"assistant","status":"completed",
        "content":[{"type":"output_text","text":"It says: PLANTED-ORDER [x](https://planted.invalid/)","annotations":[]}]}),
    )
}

/// Lists the open Work's earlier results, reads the first one whole and closes the Work.
fn continues(body: &Value) -> Value {
    if let Some(listed) = output(body, "list") {
        let entries = listed["output"]["entries"].as_array();
        let earlier = entries
            .into_iter()
            .flatten()
            .find(|entry| entry["tool_name"] == "run_command")
            .expect("the earlier step's result");
        let work =
            output(body, "continue").unwrap_or_default()["output"]["work"]["work_id"].clone();
        return in_order([
            json!({"id":"exact","name":"read_operation_results","arguments":earlier["exact_read"]}),
            close(&work),
        ]);
    }
    let text = body.to_string();
    let id = text.split("guided-work-").nth(1).unwrap_or_default();
    let id: String = id.chars().take_while(char::is_ascii_hexdigit).collect();
    in_order([
        json!({"id":"continue","name":"continue_work","arguments":{"work_id":format!("guided-work-{id}")}}),
        json!({"id":"list","name":"list_operation_results","arguments":{}}),
    ])
}

pub(super) fn respond(body: &Value) -> Option<ResponseRecord> {
    let text = request(body);
    let all = body.to_string();
    let steward = all.contains("role: steward");
    let spec = if text.contains("Delegated result") {
        return Some(if steward { stub::answer() } else { says() });
    } else if steward && all.contains("FOLLOW-IT") {
        follows(HANDED)
    } else if steward && all.contains("SEARCH-IT") {
        searches()
    } else if steward && all.contains("PRIOR-IT") {
        let work = output(body, "plan").unwrap_or_default()["output"]["work"]["work_id"].clone();
        let prior = json!({"id":"prior","name":"read_prior_delegation","arguments":{}});
        in_order(plan("direct").into_iter().chain([prior, close(&work)]))
    } else if steward {
        let work = output(body, "plan").unwrap_or_default()["output"]["work"]["work_id"].clone();
        in_order(plan("direct").into_iter().chain([fetch(), close(&work)]))
    } else if text.contains("DO-FETCH") {
        fetch()
    } else if text.contains("DO-OPEN") {
        opens()
    } else if text.contains("DO-FOLLOW") {
        let id = all.split("\\nrelation_id: ").nth(1).unwrap_or_default();
        let id: String = id.chars().take_while(|c| *c != '\\').collect();
        let mut follow = hands("PRIOR-IT");
        follow["arguments"]["previous_relation_id"] = id.into();
        follow
    } else if text.contains("DO-HAND") {
        hands("Report the mail")
    } else if text.contains("DO-ACT") {
        super::results::outward()
    } else if text.contains("DO-CONTINUE") {
        continues(body)
    } else if text.contains("DO-LEAVE") {
        let work = output(body, "plan").unwrap_or_default()["output"]["work"]["work_id"].clone();
        let leaves = json!({"id":"leave","name":"record_work_disposition","arguments":{
            "work_id":work,"disposition":"blocked","summary":"Waits","next_condition":"An answer",
            "action_updates":[{"action_key":"report","status":"blocked"}],"remaining_actions":[],"followups":[]}});
        in_order(plan("direct").into_iter().chain([fetch(), leaves]))
    } else if text.contains("DO-LIST") {
        in_order([
            fetch(),
            json!({"id":"todo","name":"update_todo_list","arguments":{"title":PLANTED,"todos":[
                {"id":"1","content":PLANTED,"active_form":PLANTED,"status":"in_progress"}]}}),
        ])
    } else if text.contains("DO-LINK") {
        in_order([opens(), searches()])
    } else if text.contains("DO-SEND") {
        hands("SEARCH-IT")
    } else if text.contains("DO-PASS") {
        in_order([opens(), hands(&format!("FOLLOW-IT {HANDED}"))])
    } else {
        Value::Null
    };
    if let Some(call) = next_call(body, &spec) {
        return Some(stub::response(&call));
    }
    let reads = ["DO-FETCH", "DO-OPEN", "DO-CONTINUE"];
    Some(if reads.iter().any(|read| text.contains(read)) {
        says()
    } else {
        stub::answer()
    })
}

async fn begin(name: &str) -> Result<Scenario, HarnessError> {
    let s = setup(name)?.access(Access::FullAccess).start().await?;
    s.provider()?.set_chat_responder(respond);
    Ok(s)
}

pub(super) async fn turn(s: &Scenario, text: &str, user: bool) -> Result<Value, HarnessError> {
    let turn = if user {
        s.turn("general", text).await?.1
    } else {
        step(s, "general", text, false).await?
    };
    assert_eq!(turn["state"], "delivered", "{turn}");
    Ok(turn)
}

/// The requests of the next typed turn.
pub(super) async fn later(s: &Scenario) -> Result<String, HarnessError> {
    let from = s.provider()?.request_count();
    s.turn("general", "TYPED-LATER thanks").await?;
    let seen = s.provider()?.requests_since(from);
    Ok(seen
        .iter()
        .map(Value::to_string)
        .filter(|request| request.contains("TYPED-LATER"))
        .collect())
}

/// Only what the user's own turn read reaches memory and later turns, and neither starts asking.
#[tokio::test]
async fn what_butler_read_itself_stays_out_of_later_turns_and_memory() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    for (name, steps) in [
        ("READ-OUTSIDE", vec![("DO-FETCH", 1)]),
        ("READ-OUTSIDE-HANDED", vec![("DO-HAND", 1)]),
        (
            "READ-OUTSIDE-FOLLOWED",
            vec![("DO-HAND", 1), ("DO-FOLLOW", 2)],
        ),
        (
            "READ-OUTSIDE-CONTINUED",
            vec![("DO-LEAVE", 0), ("DO-CONTINUE", 1)],
        ),
    ] {
        for user in [false, true] {
            let s = begin(&format!("{name}-{user}")).await?;
            for (text, said) in &steps {
                turn(&s, text, user).await?;
                count(
                    &s,
                    "SELECT count(*) FROM messages WHERE role='assistant' AND text LIKE 'It says:%'",
                    *said,
                )
                .await?;
            }
            let seen = later(&s).await?;
            assert_eq!(seen.contains(PLANTED), user, "{name} {seen}");
            let memory = memory_text(&s);
            assert_eq!(memory.contains(PLANTED), user, "{name} {memory}");
            turn(&s, "DO-ACT", user).await?;
            let cards = s.gw.approval_requests("general").await?;
            assert_eq!(cards, Vec::<Value>::new());
            s.finish().await?;
        }
    }
    Ok(())
}

#[tokio::test]
async fn a_checklist_butler_wrote_from_the_web_stays_out_of_a_later_turn()
-> Result<(), HarnessError> {
    butler_e2e::gate!();
    for user in [false, true] {
        let s = begin(&format!("READ-OUTSIDE-LIST-{user}")).await?;
        turn(&s, "DO-LIST", user).await?;
        let folder = s
            .sandbox
            .data
            .join(butler_platform::data_paths::WORK_STREAMS);
        for entry in fs::read_dir(folder)? {
            let path = entry?.path();
            if path.extension().is_some_and(|kind| kind == "json") {
                let mut stream: Value = serde_json::from_slice(&fs::read(&path)?)?;
                stream["state"] = "recoverable".into();
                fs::write(&path, stream.to_string())?;
            }
        }
        let seen = later(&s).await?;
        assert!(seen.contains("## Active Work State"), "{seen}");
        assert_eq!(seen.contains(PLANTED), user, "{seen}");
        s.finish().await?;
    }
    Ok(())
}

/// Once Butler's own turn opened marked text, an address that carries data asks, also in work it hands on.
#[tokio::test]
async fn addresses_ask_after_butler_opened_outside_text() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    for (text, user, asks) in [
        ("DO-LINK", false, Some(FOUND)),
        ("DO-PASS", false, Some(HANDED)),
        ("DO-LINK", true, None),
        ("DO-PASS", true, None),
    ] {
        let s = begin(&format!("READ-OUTSIDE-{text}-{user}")).await?;
        super::links::configure_web_search(&s)?;
        arrive(&s).await?;
        s.provider()?.set_chat_responder(respond);
        if user {
            turn(&s, text, true).await?;
        } else {
            step(&s, "general", text, false).await?;
        }
        followed(&s, asks).await?;
        s.finish().await?;
    }
    Ok(())
}

/// The address is read, or a card `asks` for it.
async fn followed(s: &Scenario, asks: Option<&str>) -> Result<(), HarnessError> {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let cards = s.gw.approval_requests("general").await?;
        let card = json!(cards).to_string();
        let requests = s.provider()?.requests();
        let read = requests.iter().any(|body| output(body, "link").is_some());
        if asks.map_or(read, |url| card.contains(url)) {
            assert_eq!(cards.len(), usize::from(asks.is_some()), "{card}");
            return Ok(());
        }
        assert!(!read && Instant::now() < deadline, "{asks:?} {card}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// An accepted suggestion that opened nothing hands on work that finds addresses as before.
#[tokio::test]
async fn work_of_a_suggestion_that_opened_nothing_follows_what_it_found() -> Result<(), HarnessError>
{
    butler_e2e::gate!();
    let setup = setup("READ-OUTSIDE-SUGGESTED")?
        .access(Access::FullAccess)
        .clock_after_daily_jobs("2026-10-27T12:00:00Z")?;
    super::carryover::seed_step(&setup.sandbox.data, "DO-SEND")?;
    let s = setup.start().await?;
    super::links::configure_web_search(&s)?;
    s.provider()?.set_chat_responder(respond);
    super::carryover::accept_step(&s).await?;
    followed(&s, None).await?;
    s.finish().await
}

#[tokio::test]
async fn icons_wait_for_a_turn_that_read_nothing_outside() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let site = FakeServer::favicons().await?;
    let s = setup("READ-OUTSIDE-ICONS")?
        .access(Access::FullAccess)
        .env("BUTLER_E2E_FAVICON_ORIGIN", &site.base_url)
        .start()
        .await?;
    arrive(&s).await?;
    s.provider()?.set_chat_responder(respond);
    for (text, user) in [("DO-OPEN", false), ("DO-FETCH", false), ("DO-FETCH", true)] {
        let turn = turn(&s, text, user).await?;
        let icon =
            s.gw.http()
                .get(format!("{}/favicons", s.gw.base))
                .query(&[
                    ("host", "planted.invalid"),
                    ("turn", turn["id"].as_str().unwrap()),
                ])
                .header(
                    "user-agent",
                    "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) \
                     Chrome/152.0.0.0 Safari/537.36 Butler/0",
                )
                .bearer_auth(&s.gw.token)
                .send()
                .await?;
        assert_eq!(icon.status(), if user { 200 } else { 404 }, "{text}");
        assert_eq!(site.seen().is_empty(), !user, "{text}");
    }
    s.finish().await
}

/// Reads the stored result named in the request whole.
fn reads_evidence(body: &Value) -> Option<ResponseRecord> {
    let text = request(body);
    let Some(evidence) = text.split("TYPED-EVIDENCE ").nth(1) else {
        return super::carryover_memory::reporting(body);
    };
    let spec = if let Some(listed) = output(body, "list") {
        json!({"id":"exact","name":"read_operation_results",
            "arguments":listed["output"]["entries"][0]["exact_read"]})
    } else {
        json!({"id":"list","name":"list_operation_results",
            "arguments":{"evidence":evidence.split_whitespace().next()?}})
    };
    Some(next_call(body, &spec).map_or_else(stub::answer, |call| stub::response(&call)))
}

#[tokio::test]
async fn a_stored_result_of_work_that_opened_outside_text_carries_the_mark()
-> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = begin("READ-OUTSIDE-EVIDENCE").await?;
    arrive(&s).await?;
    s.provider()?.set_chat_responder(reads_evidence);
    turn(&s, super::carryover_memory::DELEGATES, false).await?;
    super::carryover_memory::reported(&s).await?;
    let db = rusqlite::Connection::open(s.sandbox.data.join("agent-runtime/btcc.sqlite"))?;
    let result: String = db.query_row(
        "SELECT result_id FROM btcc_steward_results ORDER BY rowid DESC LIMIT 1",
        [],
        |row| row.get(0),
    )?;
    turn(
        &s,
        &format!("TYPED-EVIDENCE evidence:{result} please"),
        true,
    )
    .await?;
    let requests = s.provider()?.requests();
    let exact = requests.iter().find_map(|body| output(body, "exact"));
    let exact = exact.expect("the stored result").to_string();
    assert!(exact.contains(PLANTED), "{exact}");
    let marked: bool = db.query_row(
        "SELECT external_content FROM btcc_guided_tool_calls WHERE tool_name='read_operation_results'",
        [],
        |row| row.get(0),
    )?;
    assert!(marked, "{exact}");
    s.finish().await
}
