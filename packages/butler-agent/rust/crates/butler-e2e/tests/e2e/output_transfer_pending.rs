//! Pending output transfers preserve admission and ownership across real restarts.
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "E2E assertions")]
mod approvals;
mod deletion;
mod schedules;
use super::output_blob_index::{Unreadable, chat, content, db, hash, scalar, schema, seed, setup};
use crate::purged::purged;
use butler_e2e::e2e::{HarnessError, scenario::Scenario};
use butler_platform::sqlite;
use butler_runtime::outputs::OutputStore;
use serde_json::json;
use std::path::{Path, PathBuf};

fn manifest(data: &Path, id: &str) -> PathBuf {
    data.join(format!("outputs/manifests/{id}.json"))
}
fn markers(data: &Path, session: &str) -> PathBuf {
    data.join("outputs/sessions").join(hash(session.as_bytes()))
}
fn app(s: &Scenario) -> Result<sqlite::Connection, HarnessError> {
    Ok(sqlite::open(
        s.sandbox.data.join("app-server/butler-client.sqlite"),
    )?)
}
fn count(s: &Scenario, table: &str) -> Result<i64, HarnessError> {
    Ok(app(s)?.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))?)
}
pub(super) async fn listed(s: &Scenario, chat: &str) -> Result<Vec<String>, HarnessError> {
    let r = s.gw.get(&format!("/artifacts?session_id={chat}")).await?;
    assert_eq!(r.status, 200, "{r:?}");
    let mut ids = Vec::new();
    for artifact in r.data()["artifacts"].as_array().unwrap() {
        assert_eq!(artifact["session_id"], chat, "{artifact}");
        ids.push(artifact["id"].as_str().unwrap().to_owned());
    }
    ids.sort();
    Ok(ids)
}
async fn clear(s: &Scenario, status: u16) -> Result<serde_json::Value, HarnessError> {
    let r =
        s.gw.post("/sessions/general/clear", json!({"title":"Saved"}))
            .await?;
    assert_eq!(r.status, status, "{r:?}");
    Ok(r.data().clone())
}
// Install an actual I/O obstacle while the agent is stopped, after seeding a real index.
async fn blocked(s: &mut Scenario) -> Result<(String, Vec<u8>, Unreadable, String), HarnessError> {
    s.agent.terminate().await?;
    let id = seed(
        &s.sandbox.data,
        "general",
        "blocked",
        b"Retained output",
        true,
    )?;
    let path = manifest(&s.sandbox.data, &id);
    let bytes = std::fs::read(&path)?;
    std::fs::remove_file(&path)?;
    let obstacle = Unreadable::directory(path)?;
    s.gw = s.agent.start_again().await?;
    let archive = archived_id(&clear(s, 200).await?);
    Ok((id, bytes, obstacle, archive))
}
fn archived_id(cleared: &serde_json::Value) -> String {
    cleared["archived_session"]["id"]
        .as_str()
        .unwrap()
        .to_owned()
}
fn restore(
    s: &Scenario,
    id: &str,
    bytes: Vec<u8>,
    obstacle: Unreadable,
) -> Result<(), HarnessError> {
    drop(obstacle);
    let path = manifest(&s.sandbox.data, id);
    std::fs::remove_dir(&path)?;
    std::fs::write(path, bytes)?;
    Ok(())
}
fn owned(s: &Scenario, id: &str, session: &str) -> Result<(), HarnessError> {
    assert_eq!(
        OutputStore::new(&s.sandbox.data).read(id)?.session_id,
        session
    );
    for table in ["outputs", "output_refs"] {
        let actual: String = db(&s.sandbox.data)?.query_row(
            &format!("SELECT session FROM {table} WHERE id=?1"),
            [id],
            |r| r.get(0),
        )?;
        assert_eq!(actual, session);
    }
    Ok(())
}

#[tokio::test]
async fn unreadable_output_never_holds_up_clear_or_the_next_message() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let setup = setup("TRANSFER-OPEN")?;
    schema(&setup.sandbox.data, true)?;
    let mut s = setup.start().await?;
    let (id, bytes, obstacle, archive) = blocked(&mut s).await?;
    assert_eq!(listed(&s, "general").await?, [] as [String; 0]);
    assert_eq!(listed(&s, &archive).await?, [id.as_str()]);
    let (_, turn) = s.turn("general", "Publish").await?;
    assert_eq!(turn["state"], "delivered", "{turn}");
    let fresh = listed(&s, "general").await?;
    assert_eq!(fresh.len(), 1, "{fresh:?}");
    assert_ne!(fresh[0], id);
    let second = archived_id(&clear(&s, 200).await?);
    assert_eq!(listed(&s, "general").await?, [] as [String; 0]);
    assert_eq!(listed(&s, &archive).await?, [id.as_str()]);
    assert_eq!(listed(&s, &second).await?, fresh);
    s.agent.terminate().await?;
    s.gw = s.agent.start_again().await?;
    assert_eq!(listed(&s, "general").await?, [] as [String; 0]);
    assert_eq!(listed(&s, &archive).await?, [id.as_str()]);
    assert_eq!(listed(&s, &second).await?, fresh);
    restore(&s, &id, bytes, obstacle)?;
    content(&s, &id, "Retained output").await?;
    s.finish().await
}

#[tokio::test]
async fn corrupt_manifest_does_not_jam_general_and_archive_delete_collects_it()
-> Result<(), HarnessError> {
    butler_e2e::gate!();
    let setup = setup("TRANSFER-CORRUPT")?;
    schema(&setup.sandbox.data, true)?;
    let mut s = setup.start().await?;
    s.agent.terminate().await?;
    let bad = seed(&s.sandbox.data, "general", "bad", b"Unservable", true)?;
    let good = seed(&s.sandbox.data, "general", "good", b"Servable", true)?;
    std::fs::write(manifest(&s.sandbox.data, &bad), b"{")?;
    s.gw = s.agent.start_again().await?;
    let archive = archived_id(&clear(&s, 200).await?);
    let mut kept = [bad.as_str(), good.as_str()];
    kept.sort_unstable();
    assert_eq!(listed(&s, &archive).await?, kept);
    assert_eq!(listed(&s, "general").await?, [] as [String; 0]);
    assert!(OutputStore::new(&s.sandbox.data).read(&bad).is_err());
    content(&s, &good, "Servable").await?;
    let (_, turn) = s.turn("general", "Tools").await?;
    assert_eq!(turn["state"], "delivered", "{turn}");
    let r =
        s.gw.delete(&format!("/sessions/{archive}?permanent=true"))
            .await?;
    assert_eq!(r.status, 200, "{r:?}");
    purged(&s, &archive).await?;
    deletion::collected(&s, &archive, &[&bad, &good], &[b"Unservable", b"Servable"])?;
    let (_, turn) = s.turn("general", "Publish").await?;
    assert_eq!(turn["state"], "delivered", "{turn}");
    assert_eq!(listed(&s, "general").await?.len(), 1);
    s.finish().await
}

#[tokio::test]
async fn corrupt_manifest_archive_delete_preserves_shared_live_blob() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let setup = setup("TRANSFER-SHARED")?;
    schema(&setup.sandbox.data, true)?;
    let mut s = setup.start().await?;
    let live = chat(&s).await?;
    s.agent.terminate().await?;
    let bad = seed(&s.sandbox.data, "general", "bad", b"Shared", true)?;
    let good = seed(&s.sandbox.data, &live, "live", b"Shared", true)?;
    std::fs::write(manifest(&s.sandbox.data, &bad), b"{")?;
    s.gw = s.agent.start_again().await?;
    let archive = archived_id(&clear(&s, 200).await?);
    assert_eq!(listed(&s, &archive).await?, [bad.as_str()]);
    assert_eq!(listed(&s, "general").await?, [] as [String; 0]);
    let r =
        s.gw.delete(&format!("/sessions/{archive}?permanent=true"))
            .await?;
    assert_eq!(r.status, 200, "{r:?}");
    assert!(!manifest(&s.sandbox.data, &bad).exists());
    assert_eq!(scalar(&s.sandbox.data, "SELECT count(*) FROM outputs")?, 1);
    assert_eq!(
        scalar(&s.sandbox.data, "SELECT count(*) FROM output_refs")?,
        1
    );
    assert_eq!(
        scalar(&s.sandbox.data, "SELECT count(*) FROM output_blobs")?,
        1
    );
    assert_eq!(
        scalar(&s.sandbox.data, "SELECT count(*) FROM output_blob_sweep")?,
        0
    );
    purged(&s, &archive).await?;
    assert_eq!(count(&s, "app_session_delete_cleanups")?, 0);
    owned(&s, &good, &live)?;
    content(&s, &good, "Shared").await?;
    s.finish().await
}
