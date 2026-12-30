use std::collections::BTreeSet;

use butler_e2e::e2e::{
    cassette::Cassette, chatgpt_wire, fake_servers::FakeServer, matching, sanitize::Placeholders,
    scenario::Setup,
};

use super::*;
use crate::access_tiers::stub::{self, Script, call};

const BRIEF: &str = "Find current public grant deadlines.";
const URL: &str = "https://example.com/butler-web-search";
const FINDINGS: &str = "Found 1.\n- Fixture grant — [Butler Web Search Fixture](https://example.com/butler-web-search)";
const QUESTION: &str = "Want me to help draft the Fixture grant application before its deadline?";
const NEXT: &str =
    "Help the user draft the Fixture grant application from https://example.com/butler-web-search.";
const CHECK_IN: &str = "How is your grant application going?";

#[tokio::test]
async fn hidden_research_posts_linked_findings() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (url, script, server) = stub::start().await?;
    let mut s = setup(Setup::new("PROPOSAL-RESEARCH")?, &url).await?;
    s.patch_settings(
        json!({"proactive_research_browser":false}),
        "research browser",
    )
    .await?;
    let before = session_ids(&s).await?;
    seed(&s, false)?;
    set_rounds(
        &script,
        vec![
            call(
                "search",
                "web_search",
                &json!({"query":"public grant deadlines"}),
            ),
            call("read", "web_read", &json!({"url":URL})),
            findings(),
        ],
    );
    s.restart().await?;
    let row = proposal(&s).await?;
    let text = row["text"].as_str().unwrap();
    assert!(text.contains(FINDINGS));
    assert!(text.contains(URL));
    assert!(text.contains(QUESTION));
    assert!(!text.contains("NEXT:"));
    assert!(!text.contains(NEXT));
    assert_eq!(s.gw.messages("general").await?, vec![row.clone()]);
    assert_eq!(before, session_ids(&s).await?);
    assert_eq!(
        s.gw.get("/worker-activity").await?.data()["workers"],
        json!([])
    );

    let candidate = &row["initiated"]["panel"]["candidates"][0];
    assert_eq!(candidate["kind"], "research");
    assert_eq!(candidate["sources"][0]["url"], URL);
    assert!(candidate["action"].get("research_brief").is_none());
    assert!(candidate["action"].get("prompt").is_none());

    let requests = requests(&script);
    for request in &requests {
        let tools: BTreeSet<_> = chatgpt_wire::functions(request)
            .map(|tool| tool["name"].as_str().unwrap())
            .collect();
        assert_eq!(tools, BTreeSet::from(["web_read", "web_search"]));
        let encoded = request.to_string();
        for title in [
            "## Personalization Profile",
            "## Hot Cache",
            "## Project Memory",
        ] {
            assert!(!encoded.contains(title), "{title}");
        }
    }
    assert_ne!(requests.len(), 0);
    for event in s.gw.events_since(0).await? {
        assert!(!has_research_session(&event), "{event}");
    }
    s.finish().await?;
    server.abort();
    Ok(())
}

#[tokio::test]
async fn research_refuses_write_and_posts_findings() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (url, script, server) = stub::start().await?;
    let mut s = setup(Setup::new("PROPOSAL-RESEARCH-WRITE")?, &url).await?;
    seed(&s, false)?;
    set_rounds(
        &script,
        vec![
            call("w", "write_file", &json!({"path":"x.txt","content":"x"})),
            findings(),
        ],
    );
    s.restart().await?;
    assert!(
        proposal(&s).await?["text"]
            .as_str()
            .unwrap()
            .contains(FINDINGS)
    );
    let requests = requests(&script);
    let output = requests[1]["input"]
        .as_array()
        .unwrap()
        .iter()
        .find(|part| part["type"] == "function_call_output" && part["call_id"] == "w")
        .unwrap();
    let result: Value = serde_json::from_str(output["output"].as_str().unwrap())?;
    assert_eq!(result["ok"], false);
    assert_eq!(result["error"]["code"], "tool_unavailable");
    assert!(!s.sandbox.data.join("x.txt").exists());
    assert!(!s.sandbox.workspace.join("x.txt").exists());
    s.finish().await?;
    server.abort();
    Ok(())
}

#[tokio::test]
async fn research_caps_model_requests_with_final_report() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (url, script, server) = stub::start().await?;
    let mut s = setup(Setup::new("PROPOSAL-RESEARCH-LIMIT")?, &url).await?;
    seed(&s, false)?;
    let mut rounds: Vec<_> = (0..19)
        .map(|round| {
            call(
                &format!("search-{round}"),
                "web_search",
                &json!({"query":format!("public grant deadline {round}")}),
            )
        })
        .collect();
    rounds.push(findings());
    set_rounds(&script, rounds);
    s.restart().await?;
    assert!(
        proposal(&s).await?["text"]
            .as_str()
            .unwrap()
            .contains(FINDINGS)
    );
    let requests = requests(&script);
    assert_eq!(requests.len(), 20);
    assert!(requests[19].to_string().contains("Execution is settled"));
    s.finish().await?;
    server.abort();
    Ok(())
}

#[tokio::test]
async fn disabled_research_posts_only_check_in() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (url, script, server) = stub::start().await?;
    let mut s = setup(Setup::new("PROPOSAL-RESEARCH-OFF")?, &url).await?;
    let patch =
        s.gw.patch("/settings", json!({"proactive_research_enabled":false}))
            .await?;
    assert_eq!(patch.status, 200, "{}", patch.text);
    assert_eq!(
        s.gw.get("/settings").await?.data()["proactive_research_enabled"],
        false
    );
    seed(&s, true)?;
    s.restart().await?;
    assert_eq!(proposal(&s).await?["text"], CHECK_IN);
    assert_eq!(requests(&script).len(), 0);
    s.finish().await?;
    server.abort();
    Ok(())
}

#[tokio::test]
async fn accepted_research_runs_the_offered_step_as_butler_input() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (url, script, server) = stub::start().await?;
    let site = FakeServer::favicons().await?;
    let mut s = setup(
        Setup::new("PROPOSAL-RESEARCH-ACCEPT")?.env("BUTLER_E2E_FAVICON_ORIGIN", &site.base_url),
        &url,
    )
    .await?;
    s.patch_settings(
        json!({"proactive_research_browser":false}),
        "research browser",
    )
    .await?;
    seed(&s, false)?;
    set_rounds(&script, vec![findings()]);
    let checked = "Checked. [Form](https://step.invalid/)";
    script.rounds.lock().unwrap().insert(
        NEXT.into(),
        vec![
            json!({"type":"message","id":"msg_checked","role":"assistant","status":"completed",
            "content":[{"type":"output_text","text":checked,"annotations":[]}]}),
        ],
    );
    s.restart().await?;
    proposal(&s).await?;
    let accepted =
        s.gw.post(
            "/memory/pattern-proposals/bundle-grants",
            json!({"pattern_id":"research-grants","decision":"accepted","expected_revision":1}),
        )
        .await?;
    assert_eq!(accepted.status, 200, "{}", accepted.text);
    assert!(accepted.data()["turn_id"].is_null());

    let (rows, turn) = tokio::time::timeout(Duration::from_secs(90), async {
        loop {
            let rows = s.gw.messages("general").await?;
            if let Some(message) = rows.iter().find(|m| {
                m["role"] == "assistant"
                    && m["initiated"]["kind"] == "pattern_run"
                    && m["text"] == checked
            }) {
                let turn = message["turn_id"].as_str().unwrap().to_owned();
                return Ok::<_, HarnessError>((rows, turn));
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .expect("reply to accepted research step")?;
    assert!(!rows.iter().any(|m| m["role"] == "user"));
    assert_eq!(
        script
            .requests
            .lock()
            .unwrap()
            .iter()
            .filter(|request| request.to_string().contains(NEXT))
            .count(),
        1
    );
    let icon =
        s.gw.http()
            .get(format!("{}/favicons", s.gw.base))
            .query(&[("host", "step.invalid"), ("turn", turn.as_str())])
            .header(
                "user-agent",
                "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) \
             Chrome/152.0.0.0 Safari/537.36 Butler/0",
            )
            .bearer_auth(&s.gw.token)
            .send()
            .await?;
    assert_eq!(icon.status(), 404);
    assert!(site.seen().is_empty());
    s.turn("general", "Thanks.").await?;
    let later = script.requests_for("Thanks.");
    assert_ne!(later, [] as [serde_json::Value; 0]);
    assert!(
        !later
            .iter()
            .any(|request| request.to_string().contains(NEXT)),
        "the accepted step's text reached a later turn"
    );
    s.finish().await?;
    server.abort();
    Ok(())
}

#[tokio::test]
async fn accepted_research_step_asks_before_creating_a_schedule() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (url, script, server) = stub::start().await?;
    let mut s = setup(Setup::new("PROPOSAL-RESEARCH-ASKS")?, &url).await?;
    s.patch_settings(
        json!({"proactive_research_browser":false}),
        "research browser",
    )
    .await?;
    seed(&s, false)?;
    set_rounds(&script, vec![findings()]);
    script.rounds.lock().unwrap().insert(
        NEXT.into(),
        vec![
            call(
                "describe-schedule",
                "tool_describe",
                &json!({"ids":["native:create_automation"]}),
            ),
            call(
                "create-schedule",
                "tool_call",
                &json!({"id":"native:create_automation","arguments":{
                    "title":"Grant follow-up","prompt":"Check the grant deadline",
                    "schedule_type":"interval","interval_minutes":60}}),
            ),
        ],
    );
    s.restart().await?;
    proposal(&s).await?;
    let accepted =
        s.gw.post(
            "/memory/pattern-proposals/bundle-grants",
            json!({"pattern_id":"research-grants","decision":"accepted","expected_revision":1}),
        )
        .await?;
    assert_eq!(accepted.status, 200, "{}", accepted.text);

    let (cards, schedules) = tokio::time::timeout(Duration::from_secs(90), async {
        loop {
            let cards = s.gw.approval_requests("general").await?;
            let schedules = s.gw.get("/automations").await?.data()["automations"].clone();
            if !cards.is_empty() || schedules != json!([]) {
                return Ok::<_, HarnessError>((cards, schedules));
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .expect("the offered step reaches its schedule call")?;
    assert_eq!(schedules, json!([]), "schedule created without approval");
    let cards = serde_json::to_string(&cards)?;
    assert!(
        cards.contains("create_automation") && cards.contains("Check the grant deadline"),
        "{cards}"
    );
    s.finish().await?;
    server.abort();
    Ok(())
}

async fn setup(setup: Setup, url: &str) -> Result<Scenario, HarnessError> {
    let s = setup
        .stub_cassette(Cassette::load("TOOL-01")?)
        .env("BUTLER_CHATGPT_API_BASE_URL", format!("{url}/v1"))
        .clock_after_daily_jobs("2026-10-27T12:00:00Z")?
        .start()
        .await?;
    let path = s.sandbox.data.join("butler.config.json");
    let mut config: Value = serde_json::from_slice(&std::fs::read(&path)?)?;
    config["webSearch"] =
        json!({"provider":"mock","readerBackend":"disabled","planning":{"enabled":false}});
    std::fs::write(path, serde_json::to_vec(&config)?)?;
    Ok(s)
}

fn seed(s: &Scenario, check_in: bool) -> Result<(), HarnessError> {
    let mut candidates = vec![json!({
        "pattern_id":"research-grants","state":"pending","title":"Public grants","topic":"Grants",
        "route":{"to":"here"},"message":"I looked for grant deadlines.",
        "action":{"kind":"research","title":"Find deadlines","prompt":"","deliver_to":"chats",
            "research_brief":{"brief":BRIEF,"returns":"A short list with dates and links"}}
    })];
    if check_in {
        candidates.push(json!({
            "pattern_id":"check-in-grants","state":"pending","title":"Grant application","topic":"Application",
            "route":{"to":"here"},"message":CHECK_IN,
            "action":{"kind":"check_in","title":"Check in","prompt":"","deliver_to":"chats"}
        }));
    }
    let store = json!({"schema":"butler.cognition.patterns.v1","revision":1,"patterns":[],"removed":[],
        "bundles":[{"id":"bundle-grants","run_id":"proposal-grants","level":"often",
            "created_at":"2026-10-27T12:00:00Z","candidates":candidates}]});
    let path = s.sandbox.data.join("cognition/patterns");
    std::fs::create_dir_all(&path)?;
    std::fs::write(path.join("patterns.json"), serde_json::to_vec(&store)?)?;
    Ok(())
}

fn findings() -> Value {
    json!({"type":"message","id":"msg_findings","role":"assistant","status":"completed",
        "content":[{"type":"output_text","text":format!("{FINDINGS}\n\n{QUESTION}\nNEXT: {NEXT}"),"annotations":[]}]})
}

fn set_rounds(script: &Script, rounds: Vec<Value>) {
    script.rounds.lock().unwrap().insert(BRIEF.into(), rounds);
}

fn requests(script: &Script) -> Vec<Value> {
    script
        .requests
        .lock()
        .unwrap()
        .iter()
        .filter(|request| {
            matching::key("/v1/responses", request, &Placeholders::default())
                .user_request
                .starts_with(BRIEF)
        })
        .cloned()
        .collect()
}

async fn session_ids(s: &Scenario) -> Result<BTreeSet<String>, HarnessError> {
    let reply = s.gw.get("/sessions").await?;
    assert_eq!(reply.status, 200, "{}", reply.text);
    Ok(reply.data()["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|session| session["id"].as_str().unwrap().to_owned())
        .collect())
}

fn has_research_session(value: &Value) -> bool {
    match value {
        Value::Object(fields) => fields.iter().any(|(key, value)| {
            (matches!(
                key.as_str(),
                "session_id" | "sessionId" | "chat_id" | "chatId"
            ) && value.as_str().is_some_and(|id| id.starts_with("research-")))
                || has_research_session(value)
        }),
        Value::Array(items) => items.iter().any(has_research_session),
        _ => false,
    }
}
