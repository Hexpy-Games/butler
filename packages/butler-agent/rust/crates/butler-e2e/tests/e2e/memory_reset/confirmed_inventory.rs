//! Reset acceptance uses the confirmed inventory revision.
use super::super::memory_fixture::{settle, wait_parked};
use super::{count, graph, support, wait_reset};
use butler_e2e::e2e::HarnessError;
use serde_json::json;
use std::time::Duration;

#[tokio::test]
async fn checking_inventory_twice_keeps_the_first_revision_valid() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = support::setup("MEM-RESET-UNCHANGED-INVENTORY").await?;
    wait_parked(&s).await;
    let first = s.gw.post("/memory/inventory/check", json!({})).await?;
    assert_eq!(first.status, 200, "{}", first.text);
    let second = s.gw.post("/memory/inventory/check", json!({})).await?;
    assert_eq!(second.status, 200, "{}", second.text);
    assert_eq!(first.data()["revision"], second.data()["revision"]);
    let id = uuid::Uuid::new_v4().to_string();
    let accepted =
        s.gw.post(
            "/memory/reset/chat-memory",
            json!({"operation_id":id,"inventory_revision":first.data()["revision"]}),
        )
        .await?;
    assert_eq!(accepted.status, 202, "{}", accepted.text);
    wait_reset(&s, &id).await?;
    s.finish().await
}

#[tokio::test]
async fn a_reset_waits_for_a_short_writer() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = support::setup("MEM-RESET-SHORT-WRITER").await?;
    wait_parked(&s).await;
    let checked = s.gw.post("/memory/inventory/check", json!({})).await?;
    assert_eq!(checked.status, 200, "{}", checked.text);
    let lease = butler_platform::sqlite::open(
        s.sandbox
            .data
            .join("cognition/consolidation/locks/consolidation.lock.coord.sqlite"),
    )?;
    lease.execute_batch("BEGIN IMMEDIATE")?;
    let id = uuid::Uuid::new_v4().to_string();
    let (accepted, released) = tokio::join!(
        s.gw.post(
            "/memory/reset/chat-memory",
            json!({"operation_id":id,"inventory_revision":checked.data()["revision"]}),
        ),
        async move {
            tokio::time::sleep(Duration::from_millis(150)).await;
            lease.execute_batch("ROLLBACK")
        },
    );
    released?;
    let accepted = accepted?;
    assert_eq!(accepted.status, 202, "{}", accepted.text);
    wait_reset(&s, &id).await?;
    s.finish().await
}

#[tokio::test]
async fn a_delivered_turn_invalidates_the_confirmed_inventory() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (base, server) = support::profile_server().await?;
    let s = support::setup("MEM-RESET-CHANGED-INVENTORY").await?;
    support::local_model(&s, &base).await?;
    wait_parked(&s).await;
    let checked = s.gw.post("/memory/inventory/check", json!({})).await?;
    assert_eq!(checked.status, 200, "{}", checked.text);
    let old_graph = graph(&s.sandbox.data);
    let (_, turn) = s.turn("general", "I prefer concise answers.").await?;
    assert_eq!(turn["state"], "delivered");
    tokio::time::timeout(Duration::from_secs(90), async {
        loop {
            let inventory = s.gw.get("/memory/inventory").await?;
            assert_eq!(inventory.status, 200, "{}", inventory.text);
            if inventory.data()["state"] != "measured" {
                return Ok::<(), HarnessError>(());
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("inventory invalidation after a delivered turn")?;
    let id = uuid::Uuid::new_v4().to_string();
    let rejected =
        s.gw.post(
            "/memory/reset/chat-memory",
            json!({"operation_id":id,"inventory_revision":checked.data()["revision"]}),
        )
        .await?;
    assert_eq!(rejected.status, 409, "{}", rejected.text);
    assert_ne!(s.gw.get(&format!("/memory/reset/{id}")).await?.status, 200);
    settle(&s.sandbox.data).await?;
    assert_eq!(graph(&s.sandbox.data), old_graph);
    assert!(
        count(
            &old_graph,
            "SELECT COUNT(*) FROM memory_chunk_sources WHERE source_kind='conversation'"
        ) > 0
    );
    s.finish().await?;
    server.abort();
    Ok(())
}

#[tokio::test]
async fn a_revision_from_before_a_restart_is_refused() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let mut s = support::setup("MEM-RESET-RESTART-INVENTORY").await?;
    wait_parked(&s).await;
    let checked = s.gw.post("/memory/inventory/check", json!({})).await?;
    assert_eq!(checked.status, 200, "{}", checked.text);
    s.restart().await?;
    wait_parked(&s).await;
    let id = uuid::Uuid::new_v4().to_string();
    let rejected =
        s.gw.post(
            "/memory/reset/chat-memory",
            json!({"operation_id":id,"inventory_revision":checked.data()["revision"]}),
        )
        .await?;
    assert_eq!(rejected.status, 409, "{}", rejected.text);
    assert_ne!(s.gw.get(&format!("/memory/reset/{id}")).await?.status, 200);
    s.finish().await
}
