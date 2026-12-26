//! A schedule's first tool inherits grants even before its turn id is recorded.
use super::host::{Host, admin, attach, call, call_turn, snapshot, tab};
use crate::access_tiers::stub::call as call_stub;
use butler_e2e::e2e::{
    HarnessError,
    cassette::Cassette,
    gateway::turn_state,
    scenario::{Scenario, Setup},
};
use serde_json::{Value, json};
use std::{sync::Arc, time::Duration};

const ASK: &str = "Read the signed-in page";
const SITE: &str = "fixture-shop.test";
const URL: &str = "https://fixture-shop.test/account";
pub(crate) const PAGE: &str = "https://fixture-shop.test/S4/";

/// Types a short note into the page open in tab `s4`.
fn type_note() -> Value {
    json!({"tab":"s4","observation":"o1","steps":[{"action":"type","value":"hello"}]})
}

/// The calls that read the page and then type the note into it.
pub(crate) fn read_then_type() -> [Value; 3] {
    let [describe, read, typing] = read_then_type_args();
    [
        call_stub("describe", describe.0, &describe.1),
        call_stub("read", read.0, &read.1),
        call_stub("type", typing.0, &typing.1),
    ]
}

fn read_then_type_args() -> [(&'static str, Value); 3] {
    let ids = json!({"ids":["native:browser_observe","native:browser_act"]});
    let read = json!({"id":"native:browser_observe","arguments":{"tab":"s4"}});
    let typing = json!({"id":"native:browser_act","arguments":type_note()});
    [
        ("tool_describe", ids),
        ("tool_call", read),
        ("tool_call", typing),
    ]
}

/// A browser host with [`PAGE`] open, signed out, in `general`: it reads the
/// page, prepares a click or typing, and acts.
pub(crate) async fn page_host(s: &Scenario) -> Result<Host, HarnessError> {
    let host = attach(s, Arc::new(|frame: Value| Box::pin(async move {
        let typing = frame["args"]["steps"][0]["action"] == "type";
        match frame["op"].as_str() {
            Some("tab.observe") => json!({"status":"ok","tab":"s4","url":PAGE,"obs":"o1","text":"textbox Note [note]; button Leave with POST [leave-post]"}),
            Some("tab.prepare") if typing => json!({"status":"ok","tab":"s4","url":PAGE,"obs":"o1","profile":"signed_out",
                "steps":[{"action":"type","keyboard":true,"deferred":true,"hit":{"role":"focus","name":"","frame":""}}]}),
            Some("tab.prepare") => json!({"status":"ok","tab":"s4","url":PAGE,"obs":"o1","profile":"signed_out",
                "steps":[{"action":"click","submit":true,"form_post":true,"hit":{"role":"button","name":"Leave with POST","frame":""}}]}),
            Some("tab.act") => json!({"status":"ok","tab":"s4","url":PAGE,"obs":"o1","completed":1,"steps":[{"status":"completed"}]}),
            _ => json!({"status":"ok"}),
        }
    }))).await?;
    let mut page = tab("s4", "conversation:general", PAGE, "agent");
    page["profile"] = json!("signed_out");
    snapshot(&admin(s), json!([page])).await?;
    Ok(host)
}

#[tokio::test]
async fn schedule_first_browser_call_inherits_before_turn_id_is_recorded()
-> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = Setup::new("BROWSER-SCHEDULE-EARLY")?
        .stub_cassette(cassette(
            ASK,
            &[
                ("tool_describe", json!({"ids":["native:browser_observe"]})),
                (
                    "tool_call",
                    json!({"id":"native:browser_observe","arguments":{"tab":"early-tab"}}),
                ),
            ],
            "Read.",
        )?)
        .start()
        .await?;
    let admin = admin(&s);
    let target =
        s.gw.post("/sessions", json!({"kind":"chat","title":"Target"}))
            .await?;
    let target = target.data()["session"]["id"].as_str().unwrap().to_owned();
    call(&admin, "general", "signin.grant", "", json!({"site":SITE})).await?;
    let host = attach(&s, Arc::new(|frame: Value| Box::pin(async move {
        json!({"status":"ok","tab":frame["tab"],"url":URL,"obs":"o1","text":"heading Account [e1]"})
    }))).await?;
    snapshot(
        &admin,
        json!([tab(
            "early-tab",
            &format!("conversation:{target}"),
            URL,
            "agent"
        )]),
    )
    .await?;
    let created =
        s.gw.post(
            "/automations",
            json!({"title":"Read account","prompt_body":ASK,
        "target_session_id":target,"interval_seconds":3600,"browser_signin":true,"source_session_id":"general"}),
        )
        .await?;
    assert_eq!(created.status, 201, "{}", created.text);
    let automation = created.data()["automation"]["id"].as_str().unwrap();
    let held = s.provider()?.hold_next_reply(ASK);
    let run =
        s.gw.post(&format!("/automations/{automation}/run"), json!({}))
            .await?;
    assert_eq!(run.status, 202, "{}", run.text);
    let turn = run.data()["run"]["turn_id"].as_str().unwrap().to_owned();
    // Reproduce the pre-completion window deterministically, before the stub's
    // first tool. Keep the run/input binding and all authority facts intact.
    let db = rusqlite::Connection::open(s.sandbox.data.join("app-server/butler-client.sqlite"))?;
    assert_eq!(
        db.execute(
            "UPDATE app_automation_runs SET turn_id=NULL WHERE id=?1",
            [run.data()["run"]["id"].as_str().unwrap()]
        )?,
        1
    );
    drop(db);
    held.release();
    let done =
        s.gw.wait_terminal(&target, &turn, Duration::from_secs(30))
            .await?;
    assert_eq!(turn_state(&done), "delivered", "{done}\n{}", s.agent.logs());
    assert!(
        host.ops().contains(&"tab.observe".to_owned()),
        "first tool dispatched without an extra card"
    );
    assert_eq!(s.gw.approval_requests(&target).await?, Vec::<Value>::new());
    let normal = call(&admin, &target, "tab.observe", "early-tab", json!({})).await?;
    assert_eq!(normal["reason"], "signed_in_grant_required");
    let revoked = admin
        .send(
            reqwest::Method::POST,
            "/security/signins/site",
            Some(json!({"site":SITE,"revoke":true})),
            &[],
        )
        .await?;
    assert_eq!(revoked.status, 200, "{}", revoked.text);
    let revoked = call_turn(
        &admin,
        &target,
        "tab.observe",
        "early-tab",
        json!({}),
        Some(&turn),
    )
    .await?;
    assert_eq!(
        revoked["reason"], "signed_in_grant_required",
        "revocation applies to inherited grants"
    );
    s.finish().await
}

fn cassette(ask: &str, calls: &[(&str, Value)], done: &str) -> Result<Cassette, HarnessError> {
    let template = Cassette::load("TOOL-01")?;
    let mut cassette = Cassette::load("TOOL-01")?;
    cassette.exchanges.clear();
    let mut round = Vec::new();
    for (index, (name, args)) in calls.iter().enumerate() {
        let mut exchange = template.exchanges[0].clone();
        exchange.request.key.user_request = ask.into();
        exchange.request.key.round = round.clone();
        exchange.response =
            super::super::browser_usage::stub::response(&json!({"type":"function_call",
            "id":format!("fc_early_{index}"),"call_id":format!("call_early_{index}"),
            "name":name,"arguments":args.to_string(),"status":"completed"}));
        cassette.exchanges.push(exchange);
        round.extend(["function_call".into(), "function_call_output".into()]);
    }
    let mut last = template.exchanges[1].clone();
    last.request.key.user_request = ask.into();
    last.request.key.round = round;
    last.response = super::super::browser_usage::stub::response(
        &json!({"type":"message","id":"msg_early",
        "role":"assistant","status":"completed","content":[{"type":"output_text","text":done,"annotations":[]}]}),
    );
    cassette.exchanges.push(last);
    Ok(cassette)
}

/// Settings under which a schedule's run starts now and browses on its own.
async fn schedule_setup(name: &str, cassette: Cassette) -> Result<Scenario, HarnessError> {
    let s = Setup::new(name)?.stub_cassette(cassette).start().await?;
    s.patch_settings(
        json!({"browser":{"browsing_agent":"auto"},"quiet_hours_start":"01:00","quiet_hours_end":"02:00"}),
        "schedule browse settings",
    ).await?;
    Ok(s)
}

/// Runs `prompt` as a due `auto` schedule of `general` until it succeeded.
async fn run_due_schedule(s: &Scenario, prompt: &str) -> Result<(), HarnessError> {
    let created =
        s.gw.post(
            "/automations",
            json!({
                "title":"Submit fixture form","prompt_body":prompt,"target_session_id":"general",
                "access_mode":"auto","schedule_type":"once","run_at":"2000-01-01T00:00:00Z"
            }),
        )
        .await?;
    assert_eq!(created.status, 201, "{}", created.text);
    let id = created.data()["automation"]["id"].as_str().unwrap();
    let due = s.gw.post("/automations/dispatch-due", json!({})).await?;
    assert_eq!(due.status, 202, "{}", due.text);
    let path = format!("/automations/{id}/runs");
    let turn_id = tokio::time::timeout(Duration::from_secs(30), async {
        loop {
            let runs = s.gw.get(&path).await?;
            if let Some(turn) = runs.data()["runs"][0]["turn_id"].as_str() {
                break Ok::<_, HarnessError>(turn.to_owned());
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .expect("schedule run did not start")?;
    let turn =
        s.gw.wait_terminal("general", &turn_id, Duration::from_secs(30))
            .await?;
    assert_eq!(turn_state(&turn), "delivered", "{turn}");
    let runs = s.gw.get(&path).await?;
    let run = &runs.data()["runs"][0];
    assert_eq!(run["state"], "succeeded", "{run}");
    assert!(run["safe_error_code"].is_null(), "{run}");
    Ok(())
}

#[tokio::test]
async fn executor_form_post_named_by_auto_schedule_is_dispatched() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    const REQUEST: &str = "Click Leave with POST on the fixture page.";
    let steps = json!([{"action":"click","ref":"leave-post"}]);
    let mut cassette = cassette(
        REQUEST,
        &[
            ("browse", json!({"goal":REQUEST,"tab":"s4"})),
            (
                "browser_act",
                json!({"tab":"s4","observation":"o1","steps":[{"action":"click","ref":"leave-post","commits":false}]}),
            ),
        ],
        "Submitted.",
    )?;
    let mut executor = cassette.exchanges[2].clone();
    executor.request.key.round.clear();
    executor.response = crate::browser_usage::stub::response(
        &json!({"type":"message","id":"msg_submit_executor","role":"assistant","status":"completed",
        "content":[{"type":"output_text","text":json!({"notes":"","next":{"act":{"steps":steps}}}).to_string(),"annotations":[]}]}),
    );
    cassette.exchanges.insert(1, executor);
    let s = schedule_setup("BROWSE-SCHEDULE-SUBMIT", cassette).await?;
    let host = page_host(&s).await?;
    run_due_schedule(&s, REQUEST).await?;
    let requests = s.provider()?.requests();
    assert!(
        requests
            .iter()
            .flat_map(crate::browser_speed::outputs)
            .any(|result| {
                result["output"]["status"] == "needs_approval"
                    && result["output"]["reason"] == "submit"
            })
    );
    assert_eq!(host.ops().iter().filter(|op| *op == "tab.act").count(), 1);
    s.finish().await
}

/// The page the prompt names lends its site trust: typing there after reading
/// it does not ask.
#[tokio::test]
async fn auto_schedule_types_on_the_page_its_prompt_names() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    const REQUEST: &str = "Add a note on https://fixture-shop.test/S4/ today.";
    let cassette = cassette(REQUEST, &read_then_type_args(), "Typed.")?;
    let s = schedule_setup("BROWSE-SCHEDULE-TYPE", cassette).await?;
    let host = page_host(&s).await?;
    run_due_schedule(&s, REQUEST).await?;
    assert!(host.ops().contains(&"tab.observe".to_owned()));
    let typed = host.last("tab.act").expect("the typing reached the host");
    assert_eq!(typed["args"]["steps"][0]["action"], "type", "{typed}");
    assert!(
        !s.provider()?
            .requests()
            .iter()
            .flat_map(crate::browser_speed::outputs)
            .any(|result| result.to_string().contains("schedule_permission_required"))
    );
    assert_eq!(
        s.gw.approval_requests("general").await?,
        Vec::<Value>::new()
    );
    s.finish().await
}
