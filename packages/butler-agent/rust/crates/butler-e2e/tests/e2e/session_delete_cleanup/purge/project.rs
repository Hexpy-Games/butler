//! A project delete answers without waiting for the purge of its chats.
use super::script::{self, run};
use super::support::*;
use super::{chat, delete};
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
    let solo = chat(&s, "Solo").await?;
    let text = needle();
    run(&s, &solo, &text, json!([]), &format!("Reply {text}")).await?;
    crate::memory_fixture::settle(&s.sandbox.data).await?;
    let session = chat_keys(&s, &chats[0].0)?[1].clone();
    seed_allows(&s, &session)?;
    assert_eq!(active_allows(&s, &session)?, [1, 1]);

    // No memory can be written meanwhile, so the worker stays in this chat's
    // stores and reaches no chat of the project.
    let lease = rules::hold_consolidation_lease(&s.sandbox.data)?;
    delete(&s, &solo).await?;
    let app = open(&s, APP)?;
    let held = "SELECT count(*) FROM app_session_delete_cleanups \
                WHERE session_id=?1 AND keys_json IS NOT NULL";
    rules::until(|| scalar(&app, held, &solo).is_ok_and(|count| count == 1)).await;
    let path = format!("/projects/{project}?permanent=true");
    let reply = tokio::time::timeout(Duration::from_secs(5), s.gw.delete(&path))
        .await
        .expect("the reply waited for a purge")?;
    assert_eq!(reply.status, 200, "{reply:?}");
    assert_eq!(active_allows(&s, &session)?, [0, 0]);
    let receipts = scalar(
        &app,
        "SELECT count(*) FROM app_session_delete_cleanups WHERE kind='delete' AND session_id<>?1",
        &solo,
    )?;
    assert!(receipts >= 1, "no purge was left to the worker");
    drop(app);
    drop(lease);
    chats.push((solo, text));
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
