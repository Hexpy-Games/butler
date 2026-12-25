//! A running extraction window belongs to its job: the purge waits for it.
use super::script::{remembering, say};
use super::support::*;
use super::{chat, conversation, delete, graph, left_for_later, receipt};
use crate::memory_stubs::text_complete;
use crate::purged::purged;
use crate::rule_support as rules;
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
         USING(source_id) JOIN memory_claims c ON c.node_id=e.node_id \
         WHERE s.conversation_session_id=?1 AND NOT EXISTS(\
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
    // B's own node refines A's, which the second chat's words support too.
    let (own, own_source): (String, String) = db.query_row(
        "SELECT e.node_id,e.source_id FROM memory_evidence e JOIN memory_chunk_sources s \
         USING(source_id) JOIN memory_claims c ON c.node_id=e.node_id \
         WHERE s.conversation_session_id=?1 LIMIT 1",
        [&of_b],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    db.execute(
        "INSERT INTO edges(edge_id,source_node_id,target_node_id,rel_type,claim_node_id) \
         VALUES('e2e-link',?1,?2,'refines',?1)",
        [&own, &node],
    )?;
    db.execute(
        "INSERT INTO edge_evidence(edge_id,chunk_source_id,basis,extraction_version) \
         VALUES('e2e-link',?1,'user_statement','e2e'),('e2e-link',?2,'user_statement','e2e')",
        [&source, &own_source],
    )?;
    // A's claim corrects B's, so both chats are cited for it and for the edge.
    db.execute(
        "INSERT INTO memory_evidence(node_id,source_id,episode_id,revision) \
         SELECT ?1,source_id,episode_id,revision FROM memory_chunk_sources WHERE source_id=?2",
        [&node, &own_source],
    )?;
    db.execute(
        "INSERT INTO memory_aliases(node_id,surface_original,nfc_key,folded_key,source_id,\
         resolution_kind) VALUES(?1,'e2e','e2e','e2e',?2,'create')",
        [&node, &own_source],
    )?;
    db.execute(
        "INSERT INTO edges(edge_id,source_node_id,target_node_id,rel_type,claim_node_id) \
         VALUES('e2e-fix',?1,?2,'supersedes',?1)",
        [&node, &own],
    )?;
    db.execute(
        "INSERT INTO edge_evidence(edge_id,chunk_source_id,basis,extraction_version) \
         VALUES('e2e-fix',?1,'user_statement','e2e'),('e2e-fix',?2,'user_statement','e2e')",
        [&source, &own_source],
    )?;
    // A claim of A citing B reaches the search row of B's episode.
    let rows = db.execute(
        "UPDATE memory_episode_fts_v1 SET claims=claims||' '||?1 WHERE rowid IN \
         (SELECT m.id FROM memory_episode_fts_meta m JOIN memory_chunk_sources s \
         USING(episode_id) WHERE s.source_id=?2)",
        [&gone, &own_source],
    )?;
    assert_eq!(rows, 1);
    // The index is rewritten later; held here, so that the purge is what is seen.
    db.execute_batch(
        "CREATE TRIGGER e2e_hold_reindex BEFORE INSERT ON memory_episode_fts_meta \
         BEGIN SELECT RAISE(ABORT,'injected'); END",
    )?;
    // A quote of A in each stored plan of B's window.
    let plans = [
        ("memory_projection_windows", "normalized_plan_json"),
        ("memory_meaning_commits", "plan_json"),
    ];
    let plan = |table: &str, column: &str| {
        let sql = format!("SELECT {column} FROM {table} WHERE window_ref=?1");
        db.query_row(&sql, [&window], |row| row.get::<_, String>(0))
    };
    let mut planned = Vec::new();
    for (table, column) in plans {
        let mut value: Value = serde_json::from_str(&plan(table, column)?)?;
        let quotes = value["evidence"].as_object_mut().unwrap();
        let quotes = quotes.values_mut().next().unwrap().as_array_mut().unwrap();
        planned.push(quotes.len());
        quotes.push(json!({"sourceId":source,"byteStart":0,"byteEnd":gone.len(),"quote":gone}));
        let sql = format!("UPDATE {table} SET {column}=?1 WHERE window_ref=?2");
        db.execute(&sql, [value.to_string(), window.clone()])?;
    }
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
    // The setup queued B's episode for indexing; only the purge may do that.
    let episode: String = db.query_row(
        "SELECT episode_id FROM memory_chunk_sources WHERE source_id=?1",
        [&own_source],
        |row| row.get(0),
    )?;
    db.execute(
        "DELETE FROM memory_episode_fts_pending WHERE episode_id=?1",
        [&episode],
    )?;
    let queued = "SELECT count(*) FROM memory_episode_fts_pending WHERE episode_id=?1";
    assert_eq!(scalar(&db, queued, &episode)?, 0);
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
    let count = |sql: &str, key: &str| scalar(&db, sql, key);
    for sql in [
        "SELECT count(*) FROM memory_nodes WHERE id=?1",
        "SELECT count(*) FROM memory_claims WHERE node_id=?1",
    ] {
        assert_eq!(count(sql, &node)?, 0, "{sql}");
    }
    for edge in ["e2e-link", "e2e-fix"] {
        let rows = "SELECT count(*) FROM edges WHERE edge_id=?1";
        assert_eq!(count(rows, edge)?, 0, "{edge}");
    }
    let aliases = "SELECT count(*) FROM memory_aliases WHERE node_id=?1";
    assert_eq!(count(aliases, &node)?, 0);
    let claim = "SELECT count(*) FROM memory_claims WHERE node_id=?1";
    assert_eq!(count(claim, &own)?, 1);
    let superseding =
        "SELECT count(*) FROM edges WHERE target_node_id=?1 AND rel_type='supersedes'";
    assert_eq!(count(superseding, &own)?, 0);
    assert_eq!(
        count("SELECT count(*) FROM memory_nodes WHERE id=?1", &own)?,
        1
    );
    assert!(
        count(
            "SELECT count(*) FROM memory_evidence WHERE node_id=?1",
            &own
        )? > 0
    );
    let (edited, sha) = stored(&db)?;
    assert!(
        !edited.contains(&gone) && edited.contains(&kept),
        "{edited}"
    );
    // The same canonical form: a two-item array of strings.
    let hashed = json!(["extract-input", edited]).to_string();
    assert_eq!(sha, format!("{:x}", Sha256::digest(hashed)));
    for ((table, column), kept) in plans.into_iter().zip(planned) {
        let stored = plan(table, column)?;
        let value: Value = serde_json::from_str(&stored)?;
        let quotes = value["evidence"]
            .as_object()
            .unwrap()
            .values()
            .next()
            .unwrap();
        assert!(!stored.contains(&gone), "{stored}");
        assert_eq!(quotes.as_array().unwrap().len(), kept, "{table}");
    }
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
    s.agent.terminate().await?;
    let found = holders(&s.sandbox.data, &gone)?;
    assert!(
        !found
            .iter()
            .any(|path| path.starts_with("cognition/memory/generations")),
        "{found:#?}"
    );
    // B's entry comes back from what stays.
    db.execute_batch("DROP TRIGGER e2e_hold_reindex")?;
    s.gw = s.agent.start_again().await?;
    let indexed = "SELECT count(*) FROM memory_episode_fts_meta m \
         JOIN memory_episode_fts_v1 f ON f.rowid=m.id WHERE m.episode_id=?1 \
         AND instr(f.summary||f.entities||f.claims||f.source,?2)=0 AND NOT EXISTS(\
         SELECT 1 FROM memory_episode_fts_pending p WHERE p.episode_id=m.episode_id)";
    rules::until(|| {
        db.query_row(indexed, [&episode, &gone], |row| row.get::<_, i64>(0))
            .is_ok_and(|rows| rows == 1)
    })
    .await;
    s.finish().await
}
