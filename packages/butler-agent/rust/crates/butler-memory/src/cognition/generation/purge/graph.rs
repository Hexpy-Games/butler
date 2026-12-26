//! The graph side of a purge: one transaction removes the rows and records what
//! still has to be removed outside the graph.
use butler_platform::sqlite::{self, FtsErase};
use rusqlite::{Connection, TransactionBehavior, params};
use std::{collections::HashSet, path::Path};
use tokio_util::sync::CancellationToken;

use super::super::reset::survivors;
use super::{failed, inputs};
use crate::cognition::{CognitionResult, graph::GraphRepository};

/// Episodes built from conversation text of these conversations and nothing
/// else. Other source kinds only carry a conversation as provenance.
const CHUNKS: &str = "SELECT memory_chunk_id FROM memory_chunks c WHERE memory_chunk_id IS NOT NULL
  AND EXISTS(SELECT 1 FROM memory_chunk_sources s WHERE s.episode_id=c.memory_chunk_id
    AND s.source_kind='conversation' AND s.conversation_session_id IN (SELECT value FROM json_each(?1)))
  AND NOT EXISTS(SELECT 1 FROM memory_chunk_sources s WHERE s.episode_id=c.memory_chunk_id
    AND (s.source_kind<>'conversation' OR s.conversation_session_id IS NULL
      OR s.conversation_session_id NOT IN (SELECT value FROM json_each(?1))))";

/// Edges keep their nodes and support keeps them too, so the nodes of the
/// removed episodes are stripped of both, for the pruning to take them. A node
/// belongs to the window that wrote it, and so does its text, whoever else is
/// cited for it: another chat that said the same has a node of its own. A node
/// without a window goes when only the removed episodes support it, unless it
/// is what an `identity_match` or `same_claim` edge backed by another source
/// points at.
const DETACH: &str = "
CREATE TEMP TABLE purge_sources(id TEXT PRIMARY KEY);
INSERT OR IGNORE INTO purge_sources SELECT source_id FROM memory_chunk_sources
  WHERE episode_id IN reset_chunks;
CREATE TEMP TABLE purge_shared AS SELECT e.target_node_id AS id FROM edges e
  WHERE e.rel_type IN ('identity_match','same_claim')
    AND EXISTS(SELECT 1 FROM edge_evidence v WHERE v.edge_id=e.edge_id
      AND v.chunk_source_id NOT IN purge_sources);
CREATE TEMP TABLE purge_doomed(id TEXT PRIMARY KEY);
INSERT INTO purge_doomed SELECT id FROM memory_nodes WHERE window_ref IN
  (SELECT w.window_ref FROM memory_projection_windows w
    JOIN memory_projection_jobs j USING(job_id) WHERE j.episode_id IN reset_chunks);
INSERT OR IGNORE INTO purge_doomed SELECT node_id FROM (
    SELECT node_id,source_id FROM memory_evidence
    UNION ALL SELECT node_id,source_id FROM memory_aliases
    UNION ALL SELECT node_id,source_id FROM memory_mentions)
  WHERE node_id IN (SELECT id FROM memory_nodes WHERE window_ref IS NULL)
    AND node_id NOT IN reset_spared_nodes AND node_id NOT IN purge_shared
  GROUP BY node_id HAVING min(source_id IN purge_sources)=1;
DELETE FROM reset_spared_nodes WHERE id IN purge_doomed;
DELETE FROM memory_evidence WHERE node_id IN purge_doomed;
DELETE FROM memory_alias_postings WHERE alias_id IN
  (SELECT alias_id FROM memory_aliases WHERE node_id IN purge_doomed);
DELETE FROM memory_aliases WHERE node_id IN purge_doomed;
DELETE FROM memory_mentions WHERE node_id IN purge_doomed;
CREATE TEMP TABLE purge_edges AS SELECT edge_id FROM edges WHERE source_node_id IN purge_doomed
  OR target_node_id IN purge_doomed OR claim_node_id IN purge_doomed;
DELETE FROM edge_evidence WHERE edge_id IN purge_edges;
DELETE FROM memory_chunk_graph_refs WHERE (graph_ref_type='edge' AND graph_ref_id IN purge_edges)
  OR (graph_ref_type='node' AND graph_ref_id IN purge_doomed);
DELETE FROM edges WHERE edge_id IN purge_edges;
UPDATE memory_nodes SET canonical_node_id=NULL WHERE canonical_node_id IN purge_doomed;
";

/// The search rows of the episodes whose support changed may still hold the
/// removed text. They go now; the pending rows bring the entries back.
const UNINDEX_PENDING: &str = "
DELETE FROM memory_episode_fts_v1 WHERE rowid IN (SELECT id FROM memory_episode_fts_meta
  WHERE episode_id IN (SELECT episode_id FROM memory_episode_fts_pending));
DELETE FROM memory_episode_fts_meta
  WHERE episode_id IN (SELECT episode_id FROM memory_episode_fts_pending);
";

pub(super) const VECTOR_KEYS: &str = "SELECT k.value FROM memory_vector_units u, \
  json_each(u.receipt_json,'$.vector_keys') k WHERE u.receipt_json IS NOT NULL AND k.type='text'";

/// What a generation still has to remove outside its graph.
#[derive(Default)]
pub(super) struct Pending {
    pub vectors: Vec<String>,
    pub cache: bool,
    /// Project ids of pages to check; empty names the user page.
    pub pages: Vec<String>,
    /// A running extraction window still quotes something removed.
    pub windows: bool,
}

pub(super) fn prune(
    path: &Path,
    conversations: &str,
    cancellation: &CancellationToken,
) -> CognitionResult<Pending> {
    let mut db = sqlite::open(path).map_err(failed)?;
    let token = cancellation.clone();
    db.progress_handler(1000, Some(move || token.is_cancelled()));
    if !has_table(&db, "memory_chunks")? {
        return Ok(Pending::default());
    }
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS memory_purge_pending(kind TEXT NOT NULL,id TEXT NOT NULL,\
         PRIMARY KEY(kind,id)) WITHOUT ROWID",
    )
    .map_err(failed)?;
    let found: bool = db
        .query_row(
            &format!("SELECT EXISTS({CHUNKS})"),
            [conversations],
            |row| row.get(0),
        )
        .map_err(failed)?;
    if found || inputs::quoting(&db, conversations)? {
        // An older generation may lack tables and columns the removal names.
        upgrade(path)?;
        sqlite::secure_delete(&mut db, failed, |db| remove(db, conversations))?;
    } else if windows_recorded(&db)? {
        sqlite::secure_delete(&mut db, failed, edit_windows)?;
    }
    read_pending(&db)
}

fn upgrade(path: &Path) -> CognitionResult<()> {
    let mut graph = GraphRepository::open(path)?;
    let upgraded = graph.ensure_schema(&chrono::Utc::now().to_rfc3339());
    let closed = graph.close();
    upgraded.and(closed)
}

fn remove(db: &mut Connection, conversations: &str) -> CognitionResult<()> {
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(failed)?;
    tx.execute_batch(survivors::TEMP_TABLES).map_err(failed)?;
    // Rows that lack support already, such as an unfinished projection, stay.
    tx.execute_batch(survivors::SPARE_UNSUPPORTED)
        .map_err(failed)?;
    tx.execute_batch("CREATE TEMP TABLE purge_keys(id TEXT PRIMARY KEY)")
        .map_err(failed)?;
    tx.execute(
        &format!("INSERT INTO reset_chunks {CHUNKS}"),
        [conversations],
    )
    .map_err(failed)?;
    tx.execute_batch(&format!(
        "INSERT OR IGNORE INTO memory_purge_pending SELECT 'page',COALESCE(project_id,'') \
           FROM memory_chunks WHERE memory_chunk_id IN reset_chunks;
         INSERT OR IGNORE INTO memory_purge_pending VALUES('cache','');
         INSERT OR IGNORE INTO purge_keys {VECTOR_KEYS};"
    ))
    .map_err(failed)?;
    inputs::remember_nodes(&tx)?;
    tx.execute_batch(DETACH).map_err(failed)?;
    tx.execute_batch(survivors::PRUNE).map_err(failed)?;
    inputs::scrub(&tx, conversations)?;
    if has_table(&tx, "memory_episode_fts_pending")? {
        tx.execute_batch(UNINDEX_PENDING).map_err(failed)?;
    }
    tx.execute_batch(&format!(
        "INSERT OR IGNORE INTO memory_purge_pending SELECT 'vector',id FROM purge_keys \
         WHERE id NOT IN ({VECTOR_KEYS})"
    ))
    .map_err(failed)?;
    if has_table(&tx, "memory_canonical_inventory")? {
        tx.execute(
            "DELETE FROM memory_canonical_inventory \
             WHERE session_id IN (SELECT value FROM json_each(?1))",
            [conversations],
        )
        .map_err(failed)?;
    }
    tx.execute_batch(survivors::NEXT_REVISION).map_err(failed)?;
    survivors::validate(&tx).map_err(failed)?;
    tx.commit().map_err(failed)
}

/// Edits the windows an earlier attempt found running.
fn edit_windows(db: &mut Connection) -> CognitionResult<()> {
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(failed)?;
    inputs::edit_recorded(&tx)?;
    tx.commit().map_err(failed)
}

fn windows_recorded(db: &Connection) -> CognitionResult<bool> {
    db.query_row(
        "SELECT EXISTS(SELECT 1 FROM memory_purge_pending WHERE kind IN ('window','said'))",
        [],
        |row| row.get(0),
    )
    .map_err(failed)
}

fn has_table(db: &Connection, name: &str) -> CognitionResult<bool> {
    db.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?1)",
        [name],
        |row| row.get(0),
    )
    .map_err(failed)
}

pub(super) fn strings<C: FromIterator<String>>(db: &Connection, sql: &str) -> CognitionResult<C> {
    db.prepare(sql)
        .map_err(failed)?
        .query_map([], |row| row.get::<_, String>(0))
        .map_err(failed)?
        .collect::<Result<C, _>>()
        .map_err(failed)
}

fn read_pending(db: &Connection) -> CognitionResult<Pending> {
    let ids = |kind: &str| -> CognitionResult<Vec<String>> {
        strings(
            db,
            &format!("SELECT id FROM memory_purge_pending WHERE kind='{kind}'"),
        )
    };
    Ok(Pending {
        vectors: ids("vector")?,
        cache: !ids("cache")?.is_empty(),
        pages: ids("page")?,
        windows: windows_recorded(db)?,
    })
}

/// The vector keys some kept unit still names.
pub(super) fn named_vector_keys(path: &Path) -> CognitionResult<HashSet<String>> {
    let db = sqlite::open(path).map_err(failed)?;
    strings(&db, VECTOR_KEYS)
}

pub(super) fn active_episodes(path: &Path) -> CognitionResult<HashSet<String>> {
    let db = sqlite::open(path).map_err(failed)?;
    strings(
        &db,
        "SELECT memory_chunk_id FROM memory_chunks WHERE status='active'",
    )
}

/// Forgets pending work that is done.
pub(super) fn done(path: &Path, kind: &str, ids: &[String]) -> CognitionResult<()> {
    if ids.is_empty() {
        return Ok(());
    }
    let ids = serde_json::to_string(ids).map_err(failed)?;
    sqlite::open(path)
        .map_err(failed)?
        .execute(
            "DELETE FROM memory_purge_pending \
             WHERE kind=?1 AND id IN (SELECT value FROM json_each(?2))",
            params![kind, ids],
        )
        .map(drop)
        .map_err(failed)
}

/// One step of removing deleted terms from the episode index.
pub(super) fn erase_step(path: &Path, phase: FtsErase) -> CognitionResult<FtsErase> {
    const TABLE: &str = "memory_episode_fts_v1";
    let mut db = sqlite::open(path).map_err(failed)?;
    if !has_table(&db, TABLE)? {
        return Ok(FtsErase::Done);
    }
    sqlite::secure_delete(&mut db, failed, |db| {
        sqlite::fts_erase_step(db, TABLE, phase).map_err(failed)
    })
}

pub(super) fn truncate(path: &Path) -> CognitionResult<bool> {
    let db = sqlite::open(path).map_err(failed)?;
    sqlite::truncate_wal(&db).map_err(failed)
}
