use super::*;
#[tokio::test]
async fn ss3_bundle_accept_decline_events_and_restart() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let mut s = patterns::setup("SS3-PROPOSAL").await?;
    s.provider()?.set_chat_responder(responder);
    assert_eq!(
        s.gw.patch("/settings", json!({"timezone":"Asia/Seoul"}))
            .await?
            .status,
        200
    );
    patterns::seed(&s, 0, 8)?;
    patterns::enable(&s).await?;
    let store = patterns::run(&s).await?;
    let row = proposal(&s).await?;
    assert_eq!(row["text"], format!("{MESSAGE}\n\n{MESSAGE}"));
    let panel = &row["initiated"]["panel"];
    assert_eq!(panel["candidates"].as_array().unwrap().len(), 2);
    assert!(panel["candidates"][0]["action"]["prompt"].is_null());
    let path = format!(
        "/memory/pattern-proposals/{}",
        panel["bundle_id"].as_str().unwrap()
    );
    let accepted = s.gw.post(&path,json!({"pattern_id":panel["candidates"][0]["pattern_id"],"decision":"accepted","expected_revision":store["revision"]})).await?;
    assert_eq!(accepted.status, 200, "{}", accepted.text);
    let id = accepted.data()["automation_id"].as_str().unwrap();
    let automation = s.gw.get(&format!("/automations/{id}")).await?.data()["automation"].clone();
    assert_eq!(automation["target_session_id"], "general");
    assert_eq!(automation["schedule"]["kind"], "daily");
    assert_eq!(automation["schedule"]["time"], "07:50");
    assert_eq!(automation["schedule"]["tz"], "Asia/Seoul");
    assert_eq!(automation["next_run_at"], "2026-10-26T22:50:00.000Z");
    let revision = s.gw.get("/memory/pattern-proposals").await?.data()["revision"].clone();
    let declined = s.gw.post(&path,json!({"pattern_id":panel["candidates"][1]["pattern_id"],"decision":"declined","expected_revision":revision})).await?;
    assert_eq!(declined.status, 200, "{}", declined.text);
    let updated = proposal(&s).await?;
    assert_eq!(
        updated["initiated"]["panel"]["candidates"][0]["automation_id"],
        id
    );
    assert_eq!(
        updated["initiated"]["panel"]["candidates"][1]["state"],
        "declined"
    );
    let events = s.gw.events_since(0).await?;
    assert!(
        !events
            .iter()
            .any(|e| e["type"].as_str().unwrap_or("").starts_with("authority."))
    );
    assert_eq!(
        s.gw.get("/authority-requests?session_id=general")
            .await?
            .data()["requests"],
        json!([])
    );
    assert_eq!(events.iter().filter(|e| e["type"]=="message.updated" && e["payload"]["message"]["id"]==row["id"]).count(),2);
    patterns::seed(&s, 8, 4)?;
    let after = patterns::run(&s).await?;
    assert_eq!(
        after["removed"][0]["id"],
        panel["candidates"][1]["pattern_id"]
    );
    assert_eq!(messages(&s).await?.len(), 1);
    s.restart().await?;
    assert_eq!(messages(&s).await?.len(), 1);
    s.finish().await
}

#[tokio::test]
async fn quiet_proposal_waits_until_morning_without_another_trigger() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (s, address) =
        crate::chats_initiated::support::setup("SS3-QUIET", "2026-10-27T06:59:59.000Z").await?;
    s.provider()?.set_chat_responder(responder);
    patterns::seed(&s, 0, 8)?;
    patterns::enable(&s).await?;
    let store = patterns::run(&s).await?;
    assert_eq!(store["bundles"].as_array().unwrap().len(), 1);
    assert_eq!(messages(&s).await?, [] as [Value; 0]);
    tokio::time::sleep(Duration::from_millis(200)).await;
    crate::chats_initiated::support::clock(&address, "2026-10-27T07:00:00.000Z").await?;
    let row = proposal(&s).await?;
    assert_eq!(row["initiated"]["quiet"], false);
    assert_eq!(
        row["initiated"]["panel"]["candidates"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    s.finish().await
}

#[tokio::test]
async fn queued_proposal_and_report_follow_the_active_turn_and_followup() -> Result<(), HarnessError>
{
    butler_e2e::gate!();
    let (s, address) =
        crate::chats_initiated::support::setup("SS3-ORDER", "2026-10-27T12:00:00.000Z").await?;
    s.provider()?.set_chat_responder(responder);
    assert_eq!(
        s.gw.post("/sessions/general/composing", json!({}))
            .await?
            .status,
        200
    );
    patterns::seed(&s, 0, 8)?;
    patterns::enable(&s).await?;
    patterns::run(&s).await?;
    assert_eq!(messages(&s).await?, [] as [Value; 0]);
    let held = s.provider()?.hold_next_reply("Prepare the current answer.");
    let first =
        s.gw.say_turn("general", "Prepare the current answer.")
            .await?;
    s.gw.wait_turn(
        "general",
        &first,
        &["thinking", "streaming"],
        Duration::from_secs(30),
    )
    .await?;
    let followup = s.gw.post("/session-queue", json!({"chat_id":"general", "text":"Include the latest totals.", "client_message_id":uuid::Uuid::new_v4().to_string()})).await?;
    assert_eq!(followup.status, 202, "{}", followup.text);
    crate::chats_initiated::support::create(
        &s,
        "proposal-order-report",
        "general",
        "2026-10-27T12:00:00.000Z",
    )
    .await?;
    s.gw.post("/automations/dispatch-due", json!({})).await?;
    assert_eq!(
        crate::chats_initiated::support::runs(&s, "proposal-order-report").await?[0]["state"],
        "queued"
    );
    crate::chats_initiated::support::clock(&address, "2026-10-27T12:00:11.000Z").await?;
    assert_eq!(messages(&s).await?, [] as [Value; 0]);
    held.release();
    let report = crate::chats_initiated::support::report(&s, "proposal-order-report").await?;
    let proposal = proposal(&s).await?;
    let replies: Vec<_> =
        s.gw.messages("general")
            .await?
            .into_iter()
            .filter(|m| m["role"] == "assistant" && m["initiated"].is_null())
            .collect();
    assert_eq!(replies.len(), 2, "{replies:?}");
    for reply in replies {
        assert!(reply["cursor"].as_u64() < report["cursor"].as_u64());
        assert!(reply["cursor"].as_u64() < proposal["cursor"].as_u64());
    }
    s.finish().await
}

const ONCE: &str =
    "I noticed your recipes are spread across chats. Want me to gather them into one drawer group?";
const WORK: &str = "Gather the recipes from our chats into one drawer group.";
fn once_responder(request: &Value) -> Option<ResponseRecord> {
    if crate::memory_scripts::task(request)["task"] == "pattern_proposal" {
        return Some(title_response(
            &json!({"candidates":[{"lens":"productivity","kind":"once","topic":"Recipes","message":ONCE,
            "title":"Gather recipes","action":{"title":"Recipe group","prompt":WORK}}]})
            .to_string(),
        ));
    }
    crate::memory_scripts::responder(request)
}
#[tokio::test]
async fn once_suggestion_runs_in_chat_and_later_turns_read_it() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = patterns::setup("SS3-ONCE").await?;
    s.provider()?.set_chat_responder(once_responder);
    assert_eq!(
        s.gw.patch("/settings", json!({"timezone":"Asia/Seoul"}))
            .await?
            .status,
        200
    );
    patterns::seed(&s, 0, 8)?;
    patterns::enable(&s).await?;
    let store = patterns::run(&s).await?;
    let row = proposal(&s).await?;
    assert_eq!(row["text"], ONCE);
    let candidate = row["initiated"]["panel"]["candidates"][0].clone();
    assert_eq!(candidate["action"]["kind"], "once");
    assert!(candidate["action"]["prompt"].is_null());
    let path = format!(
        "/memory/pattern-proposals/{}",
        row["initiated"]["panel"]["bundle_id"].as_str().unwrap()
    );
    let accepted = s.gw.post(&path, json!({"pattern_id":candidate["pattern_id"],"decision":"accepted","expected_revision":store["revision"]})).await?;
    assert_eq!(accepted.status, 200, "{}", accepted.text);
    assert!(accepted.data()["automation_id"].is_null());
    assert!(accepted.data()["turn_id"].is_null());
    let rows = tokio::time::timeout(Duration::from_secs(90), async {
        loop {
            let rows = s.gw.messages("general").await?;
            if rows
                .iter()
                .any(|m| m["role"] == "assistant" && m["initiated"]["kind"] == "pattern_run")
            {
                return Ok::<_, HarnessError>(rows);
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .expect("reply to accepted suggestion")?;
    assert!(!rows.iter().any(|m| m["role"] == "user"));
    assert!(
        s.provider()?
            .requests()
            .iter()
            .any(|r| r.to_string().contains(WORK))
    );
    let (_, later) = s.turn("general", "Thanks.").await?;
    assert_eq!(later["state"], "delivered", "{later}");
    let requests = s.provider()?.requests();
    let last = requests
        .iter()
        .rev()
        .find(|r| r["tools"].is_array())
        .unwrap()
        .to_string();
    assert!(
        last.contains(ONCE) && last.contains("The user's answer: accepted"),
        "{last}"
    );
    s.finish().await
}

#[tokio::test]
async fn check_in_routes_keep_known_chats_and_fall_back_to_general() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = patterns::setup("SS3-CHECK-IN-ROUTES").await?;
    assert_eq!(
        s.gw.patch("/settings", json!({"timezone":"Asia/Seoul"}))
            .await?
            .status,
        200
    );
    let response =
        s.gw.post("/sessions", json!({"title":"Garden log","kind":"chat"}))
            .await?;
    assert_eq!(response.status, 201, "{}", response.text);
    let chat = response.data()["session"]["id"].clone();
    patterns::seed(&s, 0, 8)?;
    patterns::enable(&s).await?;
    s.provider()?.set_chat_responder(|request| {
        let task = crate::memory_scripts::task(request);
        if task["task"] != "pattern_proposal" {
            return crate::memory_scripts::responder(request);
        }
        let garden = task["context"]["conversations"].as_array()?.iter()
            .find(|chat| chat["title"] == "Garden log")?;
        Some(title_response(&json!({"candidates":[
            {"kind":"check_in","topic":"Garden","route":{"to":"chat","id":garden["id"]},
             "message":"How is the garden coming along?","title":"Garden check-in","action":{"title":"Garden check-in","prompt":"Update the Garden log with the latest news."}},
            {"kind":"check_in","topic":"Reading","route":{"to":"chat","id":"chat-not-in-context"},
             "message":"How is your reading going?","title":"Reading check-in","action":{"title":"Reading check-in","prompt":"Note what the user is reading now."}}
        ]}).to_string()))
    });
    let store = patterns::run(&s).await?;
    let candidates = &store["bundles"][0]["candidates"];
    assert_eq!(candidates[0]["route"], json!({"to":"chat","id":chat}));
    assert_eq!(candidates[1]["route"], json!({"to":"here"}));
    let row = proposal(&s).await?;
    assert_eq!(
        row["text"],
        "How is the garden coming along?

How is your reading going?"
    );
    let panel_candidates = row["initiated"]["panel"]["candidates"].as_array().unwrap();
    assert_eq!(panel_candidates.len(), 2);
    assert_eq!(panel_candidates[0]["state"], "pending");
    assert_eq!(panel_candidates[0]["route"], candidates[0]["route"]);
    assert_eq!(panel_candidates[1]["state"], "pending");
    assert_eq!(panel_candidates[1]["route"], candidates[1]["route"]);
    s.finish().await
}
