//! Nightly profile capture from a response with an undelivered evidence ref.
#![allow(clippy::unwrap_used, reason = "E2E assertions")]

use super::memory_reset_support as support;
use butler_e2e::e2e::HarnessError;
use butler_platform::sqlite;
use rusqlite::OpenFlags;
use serde_json::{Value, json};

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
