//! A running extraction window belongs to its job: the purge waits for it.
use super::script::{remembering, say};
use super::support::*;
use super::{chat, conversation, delete, graph, left_for_later, receipt};
use crate::memory_stubs::text_complete;
use crate::purged::purged;
use butler_e2e::e2e::HarnessError;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

#[tokio::test]
async fn purge_waits_for_a_running_extraction_window() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let mut s = remembering("PURGE-RUNNING").await?;
    let (gone, kept) = (needle(), needle());
    let (a, b) = (chat(&s, "A").await?, chat(&s, "B").await?);
    say(&s, &a, &format!("The kettle serial is {gone}.")).await?;
    say(&s, &b, &format!("The lamp colour is {kept}.")).await?;
    text_complete(&s.sandbox.data, 2).await?;
    s.agent.terminate().await?;
    let of_a = conversation(&chat_keys(&s, &a)?, &s)?;
    let of_b = conversation(&chat_keys(&s, &b)?, &s)?;
    let db = graph(&s)?;
    // A node that only A supports, quoted by a finished window of B.
    let (node, source): (String, String) = db.query_row(
        "SELECT e.node_id,e.source_id FROM memory_evidence e JOIN memory_chunk_sources s \
         USING(source_id) WHERE s.conversation_session_id=?1 AND NOT EXISTS(\
         SELECT 1 FROM memory_evidence o JOIN memory_chunk_sources t USING(source_id) \
         WHERE o.node_id=e.node_id AND t.conversation_session_id<>?1) LIMIT 1",
        [&of_a],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    let (window, state, text): (String, String, String) = db.query_row(
        "SELECT w.window_ref,w.state,w.input_json FROM memory_projection_windows w, \
         json_each(w.input_json,'$.source_units') u JOIN memory_chunk_sources s \
         ON s.source_id=json_extract(u.value,'$.ref') WHERE s.conversation_session_id=?1 LIMIT 1",
        [&of_b],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )?;
    let output: String = db.query_row(
        "SELECT output_json FROM memory_projection_windows WHERE window_ref=?1",
        [&window],
        |row| row.get(0),
    )?;
    let mut output: Value = serde_json::from_str(&output)?;
    let quotes = output["claims"][0]["evidence"].as_array_mut().unwrap();
    let own_quotes = quotes.len();
    quotes.push(json!({"unit_ref":source,"quote":gone,"occurrence":0}));
    db.execute(
        "UPDATE memory_projection_windows SET output_json=?1 WHERE window_ref=?2",
        [output.to_string(), window.clone()],
    )?;
    let mut input: Value = serde_json::from_str(&text)?;
    input["candidates"].as_array_mut().unwrap().push(json!({
        "ref":node,"type":"claim","label":gone,"aliases":[],"scope":"user","project_id":null,
        "evidence":[{"ref":source,"text":gone,"observed_at":"2026-01-01T00:00:00.000Z",
            "basis":"user"}]}));
    let quoting = input.to_string();
    // Owned by this live process, so that recovery leaves it running.
    db.execute(
        "UPDATE memory_projection_windows SET input_json=?1,state='running',owner_pid=?2,\
         owner_nonce='e2e-live' WHERE window_ref=?3",
        rusqlite::params![quoting, std::process::id(), window],
    )?;
    let stored = |db: &rusqlite::Connection| {
        db.query_row(
            "SELECT input_json,input_sha256 FROM memory_projection_windows WHERE window_ref=?1",
            [&window],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
        )
    };
    s.gw = s.agent.start_again().await?;
    delete(&s, &a).await?;
    left_for_later(&s, 0).await?;
    receipt(&s, &a)?;
    assert_eq!(stored(&db)?.0, quoting);
    db.execute(
        "UPDATE memory_projection_windows SET state=?1,owner_pid=NULL,owner_nonce=NULL \
         WHERE window_ref=?2",
        [&state, &window],
    )?;
    purged(&s, &a).await?;
    let (edited, sha) = stored(&db)?;
    assert!(
        !edited.contains(&gone) && edited.contains(&kept),
        "{edited}"
    );
    // The same canonical form: a two-item array of strings.
    let hashed = json!(["extract-input", edited]).to_string();
    assert_eq!(sha, format!("{:x}", Sha256::digest(hashed)));
    let produced: String = db.query_row(
        "SELECT output_json FROM memory_projection_windows WHERE window_ref=?1",
        [&window],
        |row| row.get(0),
    )?;
    let after: Value = serde_json::from_str(&produced)?;
    assert!(!produced.contains(&gone), "{produced}");
    assert_eq!(
        after["claims"][0]["evidence"].as_array().unwrap().len(),
        own_quotes
    );
    s.finish().await
}
