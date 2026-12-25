//! A chat created again under the id of a deleted chat that is not purged yet.
use super::script::{self, say};
use super::support::*;
use super::{chat, delete, left_for_later, receipt};
use butler_e2e::e2e::HarnessError;
use serde_json::json;
use sha2::{Digest, Sha256};

#[tokio::test]
async fn archiving_a_chat_created_again_leaves_its_context() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let setup = script::setup("PURGE-AGAIN")?;
    crate::memory_fixture::initialize_empty(&setup.sandbox.data)?;
    let mut s = script::start(setup).await?;
    let a = chat(&s, "A").await?;
    say(&s, &a, "First life.").await?;
    crate::memory_fixture::settle(&s.sandbox.data).await?;
    s.agent.terminate().await?;
    let session = chat_keys(&s, &a)?[1].clone();
    seed_allows(&s, &session)?;
    // The purge stops before it removes anything.
    open(&s, APP)?.execute_batch(
        "CREATE TRIGGER refuse_purge BEFORE UPDATE OF keys_json ON app_session_delete_cleanups \
         BEGIN SELECT RAISE(ABORT,'injected'); END;",
    )?;
    s.gw = s.agent.start_again().await?;
    delete(&s, &a).await?;
    left_for_later(&s, 0).await?;
    let again =
        s.gw.post("/sessions", json!({"kind":"chat","session_hint":a}))
            .await?;
    assert_eq!(again.status, 201, "{again:?}");
    assert_eq!(again.data()["session"]["id"], a.as_str());
    assert_eq!(active_allows(&s, &session)?, [0, 0]);
    say(&s, &a, "Second life.").await?;
    crate::memory_fixture::settle(&s.sandbox.data).await?;
    let conversation: String = open(&s, CONVERSATIONS)?.query_row(
        "SELECT conversation_session_id FROM conversation_bindings WHERE external_session_id=?1",
        [&receipt(&s, &a)?.0],
        |row| row.get(0),
    )?;
    let hash = format!("{:x}", Sha256::digest(conversation.as_bytes()));
    let sessions = s.sandbox.data.join("cognition/memory/sessions");
    std::fs::create_dir_all(&sessions)?;
    let summary = sessions.join(format!("{}.md", &hash[..32]));
    std::fs::write(&summary, "Summary of the new chat")?;
    let archived = s.gw.delete(&format!("/sessions/{a}")).await?;
    assert_eq!(archived.status, 200, "{archived:?}");
    assert!(summary.exists(), "the living chat lost its context");
    receipt(&s, &a)?;
    s.finish().await
}
