//! Nightly profile capture from a response with an undelivered evidence ref.
#![allow(clippy::unwrap_used, reason = "E2E assertions")]

use super::memory_reset_support as support;
use axum::{Json, Router, extract::State, response::IntoResponse, routing::post};
use butler_e2e::e2e::HarnessError;
use butler_e2e::e2e::fake_servers::LOCAL_MODEL;
use butler_platform::sqlite;
use chrono::{DateTime, Utc};
use rusqlite::OpenFlags;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

type Requests = Arc<Mutex<Vec<Value>>>;

#[tokio::test]
async fn profile_capture_drops_a_candidate_with_an_undelivered_ref() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (base, server) = support::profile_server_with_stray_ref().await?;
    let mut s = support::setup("MEM-PROFILE-STRAY-REF").await?;
    support::local_model(&s, &base).await?;
    let configured =
        s.gw.patch("/personalization", json!({"profiling":{"mode":"basic"}}))
            .await?;
    assert_eq!(configured.status, 200, "{}", configured.text);
    assert_eq!(
        s.turn("general", "I prefer concise answers.").await?.1["state"],
        "delivered"
    );
    support::cycle(&mut s).await?;

    let db = sqlite::open_with_flags(
        s.sandbox.data.join("cognition/profile/profile.sqlite"),
        OpenFlags::SQLITE_OPEN_READ_ONLY,
    )?;
    let entries: i64 = db.query_row("SELECT COUNT(*) FROM stable_profile_entries", [], |row| {
        row.get(0)
    })?;
    assert!(entries > 0);
    let incomplete: i64 = db.query_row(
        "SELECT COUNT(*) FROM profile_source_coverage WHERE disposition <> 'complete'",
        [],
        |row| row.get(0),
    )?;
    assert_eq!(incomplete, 0);
    let undelivered: i64 = db.query_row(
        "SELECT COUNT(*) FROM profile_candidates WHERE payload_json LIKE '%Undelivered evidence%'",
        [],
        |row| row.get(0),
    )?;
    assert_eq!(
        undelivered, 0,
        "a candidate citing an undelivered ref was kept"
    );
    drop(db);

    let mut found = false;
    for entry in std::fs::read_dir(s.sandbox.data.join("cognition/consolidation/runs"))? {
        let path = entry?.path();
        if path.extension().is_some_and(|ext| ext == "json") {
            let run: Value = serde_json::from_slice(&std::fs::read(path)?)?;
            for phase in run["phases"].as_array().unwrap() {
                if phase["phase"] == "profile_consolidation" {
                    assert_eq!(phase["status"], "ok", "{phase}");
                    found = true;
                }
            }
        }
    }
    assert!(found, "missing profile_consolidation phase");
    s.finish().await?;
    server.abort();
    Ok(())
}

async fn about_reply(
    State(requests): State<Requests>,
    Json(request): Json<Value>,
) -> axum::response::Response {
    requests.lock().unwrap().push(request.clone());
    let prompt = request["messages"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|message| message["content"].as_str())
        .find_map(|text| serde_json::from_str::<Value>(text).ok());
    let text = match prompt.as_ref() {
        Some(value) if value["task"] == "extract_profile_candidates" => {
            let observation = value["observations"].as_array().unwrap().iter().find(|v| {
                v["text"]
                    .as_str()
                    .is_some_and(|text| text.contains("rice-cake"))
            });
            let candidates = observation.map_or_else(Vec::new, |observation| {
                let reference = &observation["ref"];
                vec![
                    json!({"category":"identity","facet":"roles","summary":"Runs a rice-cake shop",
                        "sensitive_domain":false,"sensitivity":"normal","source_type":"explicit",
                        "confidence":"high","evidence_refs":[reference]}),
                    json!({"category":"cares","facet":"enduring_interests","summary":"Keeps stag beetles",
                        "sensitive_domain":false,"sensitivity":"normal","source_type":"explicit",
                        "confidence":"high","evidence_refs":[reference]}),
                    json!({"category":"identity","facet":"self_descriptions","summary":"Has high blood pressure",
                        "sensitive_domain":true,"sensitivity":"sensitive","source_type":"explicit",
                        "confidence":"high","evidence_refs":[reference]}),
                ]
            });
            json!({"candidates":candidates}).to_string()
        }
        Some(value) if value["task"] == "pattern_extraction" => json!({"updates":[]}).to_string(),
        Some(value) if value["task"] == "pattern_proposal" => json!({"candidates":[]}).to_string(),
        Some(_) => {
            json!({"status":"processed","entities":[],"items":[],"attributes":[]}).to_string()
        }
        None => "Understood.".into(),
    };
    if request["stream"] == true {
        let first = json!({"id":"stub","object":"chat.completion.chunk","model":LOCAL_MODEL,
            "choices":[{"index":0,"delta":{"role":"assistant","content":text},"finish_reason":null}]});
        let last = json!({"id":"stub","object":"chat.completion.chunk","model":LOCAL_MODEL,
            "choices":[{"index":0,"delta":{},"finish_reason":"stop"}],"usage":{"prompt_tokens":20,"completion_tokens":10,"total_tokens":30}});
        (
            [("content-type", "text/event-stream")],
            format!("data: {first}\n\ndata: {last}\n\ndata: [DONE]\n\n"),
        )
            .into_response()
    } else {
        Json(json!({"id":"stub","object":"chat.completion","model":LOCAL_MODEL,
            "choices":[{"index":0,"message":{"role":"assistant","content":text},"finish_reason":"stop"}],
            "usage":{"prompt_tokens":20,"completion_tokens":10,"total_tokens":30}})).into_response()
    }
}

#[tokio::test]
async fn basic_profile_shows_about_the_user_without_health() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let requests = Requests::default();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let base = format!("http://{}", listener.local_addr()?);
    let router = Router::new()
        .route("/v1/chat/completions", post(about_reply))
        .with_state(requests.clone());
    let server = tokio::spawn(async move {
        axum::serve(listener, router).await.unwrap();
    });
    let mut s = support::setup("MEM-PROFILE-ABOUT").await?;
    let onboarding_time = "2026-10-01T00:00:00.000Z";
    std::fs::create_dir_all(s.sandbox.data.join("personalization"))?;
    std::fs::write(
        s.sandbox.data.join("personalization/onboarding.json"),
        json!({
            "schema": "butler.first_chat_onboarding.v1",
            "status": "complete",
            "gateway": "any",
            "fields": {"work":"Pastry chef","interests":"Film photography"},
            "skipped_fields": [],
            "created_at": onboarding_time,
            "updated_at": onboarding_time,
            "completed_at": onboarding_time
        })
        .to_string(),
    )?;
    support::local_model(&s, &base).await?;
    let configured =
        s.gw.patch("/personalization", json!({"profiling":{"mode":"basic"}}))
            .await?;
    assert_eq!(configured.status, 200, "{}", configured.text);
    assert_eq!(
        s.turn(
            "general",
            "I run a rice-cake shop and keep stag beetles. I have high blood pressure."
        )
        .await?
        .1["state"],
        "delivered"
    );
    support::cycle(&mut s).await?;
    assert_eq!(
        s.turn("general", "Any ideas for this weekend?").await?.1["state"],
        "delivered"
    );

    {
        let requests = requests.lock().unwrap();
        let contents = requests.iter().flat_map(|request| {
            request["messages"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|message| message["content"].as_str())
        });
        let section = contents
            .clone()
            .rev()
            .find_map(|text| {
                text.find("# Runtime Profile Projection")
                    .map(|start| &text[start..])
            })
            .map(|text| text.split_once("\n# ").map_or(text, |(section, _)| section))
            .unwrap();
        let extraction = contents
            .filter_map(|content| serde_json::from_str::<Value>(content).ok())
            .find(|prompt| prompt["task"] == "extract_profile_candidates")
            .unwrap();
        let day = DateTime::parse_from_rfc3339(
            extraction["observations"][0]["observed_at"]
                .as_str()
                .unwrap(),
        )
        .unwrap()
        .with_timezone(&Utc)
        .format("%Y-%m-%d");
        for expected in [
            "## About the user".to_owned(),
            "- Work (user-stated): Pastry chef (last mentioned 2026-10-01)".into(),
            "- Interests (user-stated): Film photography (last mentioned 2026-10-01)".into(),
            format!("- Role: Runs a rice-cake shop (last mentioned {day})"),
            format!("- Interest: Keeps stag beetles (last mentioned {day})"),
        ] {
            assert!(
                section.contains(&expected),
                "Missing {expected} in {section}"
            );
        }
        assert!(!section.contains("blood pressure"), "{section}");
    }
    s.finish().await?;
    server.abort();
    Ok(())
}
