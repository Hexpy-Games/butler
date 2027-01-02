//! Who wrote a schedule's instruction decides whether what its runs read is kept.
use super::own_work::request;
use super::read_outside::{PLANTED, later, respond, turn};
use super::*;
use crate::access_tiers::authority::approve;
use crate::butler_step::{memory_text, step};
use crate::manage_chats::stub::next_call;
use butler_e2e::e2e::{cassette::ResponseRecord, scenario::Access};

const PROMPT: &str = "DO-FETCH for the schedule";

/// Makes or rewrites the schedule `news`.
fn writes(body: &Value) -> Option<ResponseRecord> {
    let text = request(body);
    let call = if text.contains("DO-MAKE") {
        json!({"id":"write","name":"create_automation","arguments":{"id":"news","title":"News","prompt":PROMPT,
            "session_id":"general","schedule_type":"interval","interval_minutes":1440}})
    } else if text.contains("DO-REWRITE") {
        json!({"id":"write","name":"update_automation","arguments":{"id":"news",
            "prompt_body":format!("{PROMPT}, {}", if text.contains("TYPED-") { "theirs" } else { "mine" })}})
    } else {
        return respond(body);
    };
    Some(next_call(body, &call).map_or_else(stub::answer, |call| stub::response(&call)))
}

async fn begin(name: &str) -> Result<Scenario, HarnessError> {
    let s = setup(name)?.access(Access::FullAccess).start().await?;
    s.provider()?.set_chat_responder(writes);
    Ok(s)
}

async fn run(s: &Scenario, id: &str) -> Result<(), HarnessError> {
    let run =
        s.gw.post(&format!("/automations/{id}/run"), json!({}))
            .await?;
    assert_eq!(run.status, 202, "{}", run.text);
    Ok(())
}

/// Whether the next turn and memory keep what the run read, once `said` runs reported.
async fn kept(s: &Scenario, said: i64) -> Result<bool, HarnessError> {
    count(
        s,
        "SELECT count(*) FROM messages WHERE role='assistant' AND text LIKE 'It says:%'",
        said,
    )
    .await?;
    let kept = later(s).await?.contains(PLANTED);
    assert_eq!(memory_text(s).contains(PLANTED), kept);
    assert_eq!(
        s.gw.approval_requests("general").await?,
        Vec::<Value>::new()
    );
    Ok(kept)
}

async fn in_app(s: &Scenario) -> Result<(), HarnessError> {
    let made = s
        .gw
        .post(
            "/automations",
            json!({"id":"news","title":"News","prompt_body":PROMPT,"target_session_id":"general","interval_seconds":86400}),
        )
        .await?;
    assert_eq!(made.status, 201, "{}", made.text);
    Ok(())
}

#[tokio::test]
async fn only_a_schedule_the_user_wrote_keeps_what_it_read() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    for (name, users) in [("TYPED", true), ("STEP", false), ("APP", true)] {
        let s = begin(&format!("SCHEDULE-ORIGIN-{name}")).await?;
        if name == "APP" {
            in_app(&s).await?;
        } else {
            turn(&s, &format!("{name}-ASKS DO-MAKE"), users).await?;
        }
        run(&s, "news").await?;
        assert_eq!(kept(&s, 1).await?, users, "{name}");
        s.finish().await?;
    }
    Ok(())
}

/// The card shows the exact call, so the user's yes makes the schedule theirs.
#[tokio::test]
async fn a_schedule_approved_on_its_full_card_is_the_users() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = begin("SCHEDULE-ORIGIN-CARD").await?;
    let asked = step(&s, "general", "STEP-ASKS DO-MAKE", true).await?;
    assert_eq!(asked["state"], "waiting_for_form", "{asked}");
    let card = json!(s.gw.approval_requests("general").await?).to_string();
    assert!(card.contains(PROMPT), "{card}");
    approve(&s, "general", "allow", None).await?;
    let id = asked["id"].as_str().unwrap_or_default();
    s.gw.wait_terminal("general", id, Duration::from_secs(30))
        .await?;
    run(&s, "news").await?;
    assert!(kept(&s, 1).await?);
    s.finish().await
}

/// The suggestion card leaves the instruction out, so a yes to it does not make it the user's.
#[tokio::test]
async fn an_accepted_suggestion_stays_butlers() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let setup = setup("SCHEDULE-ORIGIN-SUGGESTED")?.access(Access::FullAccess);
    let folder = setup.sandbox.data.join("cognition/patterns");
    fs::create_dir_all(&folder)?;
    let store = json!({"schema":"butler.cognition.patterns.v1","revision":1,"patterns":[],"removed":[],
        "bundles":[{"id":"bundle-step","run_id":"step","level":"often","created_at":"2026-10-27T12:00:00Z",
            "candidates":[{"pattern_id":"check_in_step","state":"pending","title":"News","topic":"News",
                "route":{"to":"here"},"message":"Every morning?","action":{"kind":"schedule","title":"News",
                    "prompt":PROMPT,"schedule":{"type":"daily","time":"08:00"},"deliver_to":"chats"}}]}]});
    fs::write(folder.join("patterns.json"), store.to_string())?;
    let s = setup.start().await?;
    s.provider()?.set_chat_responder(writes);
    let accepted =
        s.gw.post(
            "/memory/pattern-proposals/bundle-step",
            json!({"pattern_id":"check_in_step","decision":"accepted","expected_revision":1}),
        )
        .await?;
    assert_eq!(accepted.status, 200, "{}", accepted.text);
    let id = accepted.data()["automation_id"]
        .as_str()
        .unwrap_or_default();
    run(&s, id).await?;
    assert!(!kept(&s, 1).await?);
    s.finish().await
}

#[tokio::test]
async fn whoever_rewrites_the_instruction_last_owns_the_schedule() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = begin("SCHEDULE-ORIGIN-REWRITTEN").await?;
    in_app(&s).await?;
    turn(&s, "STEP-CHANGES DO-REWRITE", false).await?;
    let renamed =
        s.gw.send(
            reqwest::Method::PATCH,
            "/automations/news",
            Some(json!({"title":"Daily news"}).to_string()),
        )
        .await?;
    assert_eq!(renamed.status, 200, "{}", renamed.text);
    run(&s, "news").await?;
    assert!(!kept(&s, 1).await?);
    turn(&s, "TYPED-CHANGES DO-REWRITE", true).await?;
    run(&s, "news").await?;
    assert!(kept(&s, 2).await?);
    s.finish().await
}

#[tokio::test]
async fn a_deleted_chat_leaves_the_users_schedule_theirs() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = begin("SCHEDULE-ORIGIN-DELETED").await?;
    let chat = other(&s).await?;
    s.turn(&chat, "TYPED-ASKS DO-MAKE").await?;
    let gone =
        s.gw.delete(&format!("/sessions/{chat}?permanent=true"))
            .await?;
    assert!(gone.status < 300, "{}", gone.text);
    run(&s, "news").await?;
    assert!(kept(&s, 1).await?);
    s.finish().await
}

async fn other(s: &Scenario) -> Result<String, HarnessError> {
    let made =
        s.gw.post("/sessions", json!({"title":"Other","kind":"chat"}))
            .await?;
    Ok(made.data()["session"]["id"]
        .as_str()
        .unwrap_or_default()
        .to_owned())
}

/// A waiting run takes instruction and writer together; a retry keeps the writer it was sent with.
#[tokio::test]
async fn a_waiting_run_and_a_retry_keep_instruction_and_writer_together() -> Result<(), HarnessError>
{
    butler_e2e::gate!();
    let s = begin("SCHEDULE-ORIGIN-WAITING").await?;
    in_app(&s).await?;
    let chat = other(&s).await?;
    let gate = s.provider()?.hold_turn_reply("TYPED-LONG");
    let long = s.gw.say_turn("general", "TYPED-LONG").await?;
    run(&s, "news").await?;
    step(&s, &chat, "STEP-CHANGES DO-REWRITE", false).await?;
    let turns = rusqlite::Connection::open(s.sandbox.data.join("agent-runtime/btcc.sqlite"))?;
    turns.execute_batch(&format!(
        "CREATE TRIGGER refuse_delivery BEFORE INSERT ON btcc_delivery_outbox WHEN NEW.turn_id<>'{long}'
         BEGIN SELECT RAISE(ABORT,'injected'); END;"
    ))?;
    gate.release();
    s.gw.wait_terminal("general", &long, Duration::from_secs(30))
        .await?;
    count(&s, "SELECT count(*) FROM turns WHERE state='failed'", 1).await?;
    let failed: String =
        db(&s).query_row("SELECT id FROM turns WHERE state='failed'", [], |row| {
            row.get(0)
        })?;
    turns.execute_batch("DROP TRIGGER refuse_delivery")?;
    s.turn(&chat, "TYPED-CHANGES DO-REWRITE").await?;
    let again =
        s.gw.post(&format!("/turns/{failed}/retry"), json!({}))
            .await?;
    assert_eq!(again.status, 202, "{}", again.text);
    assert!(!kept(&s, 1).await?);
    s.finish().await
}
