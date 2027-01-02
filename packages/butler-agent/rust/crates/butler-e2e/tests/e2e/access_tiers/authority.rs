//! Shared assertions for permission-tier and Linux approval scenarios.
#![allow(dead_code, reason = "shared by several E2E test binaries")]
use super::stub::Script;
use butler_e2e::e2e::{
    HarnessError,
    gateway::{tool_rows, turn_state},
    scenario::Scenario,
};
use serde_json::{Value, json};
use std::{sync::Arc, time::Duration};

pub(in super::super) async fn paused(
    s: &Scenario,
    chat: &str,
    prompt: &str,
) -> Result<String, HarnessError> {
    let id = s.gw.say_turn(chat, prompt).await?;
    let turn =
        s.gw.wait_turn(
            chat,
            &id,
            &["waiting_for_form", "delivered", "failed"],
            Duration::from_secs(20),
        )
        .await?;
    assert_eq!(
        turn_state(&turn),
        "waiting_for_form",
        "{turn}\n{}",
        s.agent.logs()
    );
    Ok(id)
}
pub(in super::super) async fn approve(
    s: &Scenario,
    chat: &str,
    action: &str,
    scope: Option<&str>,
) -> Result<(), HarnessError> {
    for card in s.gw.approval_requests(chat).await? {
        let reference = card["request_ref"].as_str().unwrap();
        let reply =
            s.gw.post(
                &format!("/authority-requests/{reference}/{action}?session_id={chat}"),
                scope.map_or_else(|| json!({}), |scope| json!({"scope":scope})),
            )
            .await?;
        assert_eq!(reply.status, 202, "{reply:?}");
    }
    Ok(())
}
pub(in super::super) async fn delivered(
    s: &Scenario,
    chat: &str,
    id: &str,
) -> Result<(), HarnessError> {
    let turn =
        s.gw.wait_terminal(chat, id, Duration::from_secs(20))
            .await?;
    assert_eq!(turn_state(&turn), "delivered", "{turn}\n{}", s.agent.logs());
    Ok(())
}
pub(in super::super) fn assert_counts(
    s: &Scenario,
    id: &str,
    total: u64,
    pending: u64,
) -> Result<(), HarnessError> {
    let db = rusqlite::Connection::open(s.sandbox.data.join("agent-runtime/btcc.sqlite"))?;
    let counts: (u64,u64) = db.query_row("SELECT count(*),coalesce(sum(decision='pending'),0) FROM btcc_authority_requests WHERE source_turn_id=?1", [id], |row| Ok((row.get(0)?,row.get(1)?)))?;
    assert_eq!(counts, (total, pending));
    Ok(())
}

pub(in super::super) async fn save_command_rule(
    s: &Scenario,
    pattern: &str,
) -> Result<(), HarnessError> {
    rusqlite::Connection::open(s.sandbox.data.join("agent-runtime/btcc.sqlite"))?.execute(
        "INSERT INTO btcc_permission_rules(rule_id,effect,kind,pattern,owner_session_id,created_at)
         VALUES(?1,'allow','command_prefix',?2,NULL,?3)",
        rusqlite::params![
            uuid::Uuid::new_v4().to_string(),
            pattern,
            butler_e2e::e2e::fixtures::FIXTURE_TIME
        ],
    )?;
    let listed = s.gw.get("/authority-permissions").await?;
    assert_eq!(listed.status, 200, "{}", listed.text);
    assert!(
        listed.data()["permissions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["target"] == pattern && row["scope"] == "always")
    );
    Ok(())
}

pub(in super::super) async fn outputs(
    s: &Scenario,
    chat: &str,
    id: &str,
    script: &Arc<Script>,
    prompt: &str,
) -> Result<Vec<String>, HarnessError> {
    let rows = tool_rows(&s.gw.messages(chat).await?, id);
    let requests = script.requests_for(prompt);
    let inputs = requests
        .last()
        .and_then(|request| request["input"].as_array())
        .unwrap();
    let mut output = Vec::new();
    for row in rows {
        let raw = inputs
            .iter()
            .rev()
            .find(|item| {
                item["type"] == "function_call_output" && item["call_id"] == row["tool_call_id"]
            })
            .and_then(|item| item["output"].as_str())
            .ok_or_else(|| {
                HarnessError(format!(
                    "Missing delivered feedback for {}",
                    row["tool_call_id"]
                ))
            })?;
        assert!(!raw.contains("authority_pending"));
        let value: Value = serde_json::from_str(raw)?;
        let body = value
            .get("output")
            .filter(|v| v.is_object())
            .unwrap_or(&value);
        // Failed operations have model feedback but no output artifact (PROJECT-WORKSPACE).
        // Successful results must also remain readable through the public inspector.
        if body["ok"] == true {
            let evidence = s.gw.operation_output(id, &row).await?;
            assert!(!evidence.contains("authority_pending"));
        }
        output.push(raw.to_owned());
    }
    Ok(output)
}
