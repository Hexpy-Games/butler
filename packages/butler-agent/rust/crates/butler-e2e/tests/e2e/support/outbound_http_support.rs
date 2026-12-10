//! HTTP logging configuration and recorded call assertions.
#![allow(
    dead_code,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "E2E helpers shared by several test binaries; test assertions"
)]

use butler_e2e::e2e::HarnessError;
use serde_json::json;

pub(crate) async fn logging(
    s: &butler_e2e::e2e::scenario::Scenario,
    level: &str,
) -> Result<(), HarnessError> {
    s.gw.patch("/settings", json!({"diagnostics_enabled":true}))
        .await?;
    let reply =
        s.gw.send(
            reqwest::Method::PUT,
            "/logs/config",
            Some(json!({"level":level,"category_levels":{}}).to_string()),
        )
        .await?;
    assert_eq!(reply.status, 200);
    Ok(())
}
/// Match recorded completions to an independent fixture's wire-call counter.
pub(crate) async fn http_calls(
    s: &butler_e2e::e2e::scenario::Scenario,
    endpoint: &str,
) -> Result<Vec<serde_json::Value>, HarnessError> {
    let endpoint = url::Url::parse(endpoint).unwrap();
    let reply = s.gw.get("/logs?category=http.client&limit=1000").await?;
    Ok(reply.data()["rows"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| {
            row["event"] == "http.request"
                && row["attrs"]["port"].as_u64() == endpoint.port_or_known_default().map(u64::from)
                && (endpoint.path() == "/"
                    || row["attrs"]["path"]
                        .as_str()
                        .and_then(|p| p.split('?').next())
                        == Some(endpoint.path()))
        })
        .cloned()
        .collect())
}
