//! A project delete answers without waiting for the purge of its chats.
use super::script::{self, run};
use super::support::*;
use crate::purged::purged;
use crate::rule_support as rules;
use butler_e2e::e2e::HarnessError;
use serde_json::json;
use std::{path::PathBuf, time::Duration};

#[tokio::test]
async fn project_delete_does_not_wait_for_the_purge() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let setup = script::setup("PURGE-PROJECT")?;
    crate::memory_fixture::initialize_empty(&setup.sandbox.data)?;
    let mut s = script::start(setup).await?;
    let created =
        s.gw.post(
            "/projects",
            json!({"source":"scratch","display_name":"Held"}),
        )
        .await?;
    assert_eq!(created.status, 201, "{created:?}");
    let project = created.data()["project"]["id"].as_str().unwrap().to_owned();
    let mut chats = Vec::new();
    for _ in 0..3 {
        let created =
            s.gw.post("/sessions", json!({"kind":"project","project_id":project}))
                .await?;
        assert_eq!(created.status, 201, "{created:?}");
        let chat = created.data()["session"]["id"].as_str().unwrap().to_owned();
        let text = needle();
        run(&s, &chat, &text, json!([]), &format!("Reply {text}")).await?;
        chats.push((chat, text));
    }
    crate::memory_fixture::settle(&s.sandbox.data).await?;
    // The worker takes chats by id and a project lists them by age. With the
    // lowest id made the youngest, a delete that waits for each chat in turn
    // meets the one the worker is holding.
    let lowest = chats.iter().map(|(chat, _)| chat).min().unwrap();
    open(&s, APP)?.execute(
        "UPDATE chats SET created_at='9999-01-01T00:00:00.000Z' WHERE id=?1",
        [lowest],
    )?;

    // No memory can be written meanwhile, so the first purge cannot finish.
    let lease = rules::hold_consolidation_lease(&s.sandbox.data)?;
    let path = format!("/projects/{project}?permanent=true");
    let reply = tokio::time::timeout(Duration::from_secs(5), s.gw.delete(&path))
        .await
        .expect("the reply waited for a purge")?;
    assert_eq!(reply.status, 200, "{reply:?}");
    let receipts: i64 = open(&s, APP)?.query_row(
        "SELECT count(*) FROM app_session_delete_cleanups WHERE kind='delete'",
        [],
        |row| row.get(0),
    )?;
    assert!(receipts >= 1, "no purge was left to the worker");
    drop(lease);
    for (chat, _) in &chats {
        purged(&s, chat).await?;
    }
    s.agent.terminate().await?;
    for (_, text) in &chats {
        assert_eq!(holders(&s.sandbox.data, text)?, [] as [PathBuf; 0]);
    }
    s.gw = s.agent.start_again().await?;
    s.finish().await
}
