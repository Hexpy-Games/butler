//! A prior park can precede discovery of newly committed standalone sources.
use super::*;
use butler_platform::sqlite;
use rusqlite::{OpenFlags, OptionalExtension};
use tokio::time::Instant;

pub(super) async fn settle(s: &Scenario) -> Result<(), HarnessError> {
    let data = &s.sandbox.data;
    let source = sqlite::open_with_flags(
        data.join("runtime/conversation-store.sqlite"),
        OpenFlags::SQLITE_OPEN_READ_ONLY,
    )?;
    let head: u64 = source.query_row(
        "SELECT COALESCE(MAX(seq),0) FROM conversation_source_changes",
        [],
        |row| row.get(0),
    )?;
    drop(source);
    let memory = data.join("cognition/memory");
    let active: Value =
        serde_json::from_slice(&std::fs::read(memory.join("active-generation.json"))?)?;
    let graph = memory
        .join("generations")
        .join(active["generation_id"].as_str().unwrap())
        .join("graph.sqlite");
    // The consumer commits this watermark only after registering every source
    // in the change page. Turn-only settlement cannot cover imported messages.
    let mut deadline = Instant::now() + Duration::from_secs(30);
    let mut last_seen = None;
    loop {
        let db = sqlite::open_with_flags(&graph, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        let watermark: Option<u64> = db
            .query_row(
                "SELECT CAST(value AS INTEGER) FROM memory_state WHERE key='canonical_catchup_change_seq'",
                [],
                |row| row.get(0),
            )
            .optional()?;
        drop(db);
        if watermark.is_some_and(|seq| seq >= head)
            && super::super::memory_idle::catchup_checkpoint_current(data, &graph)
        {
            break;
        }
        if watermark > last_seen {
            last_seen = watermark;
            deadline = Instant::now() + Duration::from_secs(30);
        }
        assert!(
            Instant::now() < deadline,
            "canonical source changes reconciled before consolidation"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    super::super::memory_fixture::settle(data).await
}
