//! Lossless survivor closure for the shared graph. Canonical sources are untouched.
use butler_platform::sqlite;
use rusqlite::Connection;
use std::{io, path::Path};
use tokio_util::sync::CancellationToken;

pub(super) fn prune(
    root: &Path,
    graph: &Path,
    project: Option<&str>,
    origin: Option<&str>,
    generation: &str,
    reextract: bool,
    token: &CancellationToken,
) -> io::Result<()> {
    let mut db = sqlite::open(graph).map_err(io::Error::other)?;
    let cancellation = token.clone();
    db.progress_handler(1000, Some(move || cancellation.is_cancelled()));
    let tx = db
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(io::Error::other)?;
    tx.execute_batch(TEMP_TABLES).map_err(io::Error::other)?;
    if reextract {
        tx.execute_batch("DELETE FROM memory_state WHERE key LIKE 'canonical_catchup_%'")
            .map_err(io::Error::other)?;
    } else {
        crate::coordination::capture_project_admission_floor(root, &tx, token, project, origin)?;
    }
    tx.execute("INSERT INTO reset_chunks SELECT memory_chunk_id FROM memory_chunks c WHERE (?1 IS NULL OR project_id=?1) AND (?2 IS NULL OR conversation_session_id IN (SELECT id FROM reset_scope_sessions)) AND EXISTS(SELECT 1 FROM memory_chunk_sources s WHERE s.episode_id=c.memory_chunk_id AND (s.source_kind='conversation' OR (?1 IS NOT NULL AND c.status='forgotten' AND s.source_kind='explicit_record')))", (project, origin)).map_err(io::Error::other)?;
    if let Some(project) = project {
        tx.execute_batch("CREATE TABLE IF NOT EXISTS memory_project_resets(project_id TEXT PRIMARY KEY,epoch TEXT NOT NULL)").map_err(io::Error::other)?;
        tx.execute("INSERT INTO memory_project_resets(project_id,epoch) VALUES(?1,?2) ON CONFLICT(project_id) DO UPDATE SET epoch=excluded.epoch", (project, generation)).map_err(io::Error::other)?;
    }
    tx.execute_batch(PRUNE).map_err(io::Error::other)?;
    tx.execute(
        "UPDATE memory_projection_jobs SET generation=?1",
        [generation],
    )
    .map_err(io::Error::other)?;
    tx.execute(
        "UPDATE memory_hot_cache_outcomes SET generation=?1",
        [generation],
    )
    .map_err(io::Error::other)?;
    tx.execute_batch(NEXT_REVISION).map_err(io::Error::other)?;
    validate(&tx)?;
    tx.commit().map_err(io::Error::other)?;
    db.execute_batch("PRAGMA wal_checkpoint(TRUNCATE)")
        .map_err(io::Error::other)?;
    butler_platform::secure_fs::sync_path(graph)
}

pub(in crate::cognition::generation) fn validate(db: &Connection) -> io::Result<()> {
    let mut foreign_keys = db
        .prepare("PRAGMA foreign_key_check")
        .map_err(io::Error::other)?;
    if foreign_keys
        .query([])
        .map_err(io::Error::other)?
        .next()
        .map_err(io::Error::other)?
        .is_some()
    {
        return Err(io::Error::other("Surviving graph has broken references"));
    }
    Ok(())
}

/// Whether something still supports the edge.
macro_rules! edge_supported {
    () => {
        "EXISTS(SELECT 1 FROM edge_evidence e WHERE e.edge_id=edges.edge_id) OR EXISTS(SELECT 1 FROM memory_chunk_graph_refs r WHERE r.graph_ref_type='edge' AND r.graph_ref_id=edges.edge_id)"
    };
}

/// The nodes something refers to.
macro_rules! keep_direct {
    () => {
        "INSERT OR IGNORE INTO reset_keep_nodes SELECT node_id FROM memory_evidence;
INSERT OR IGNORE INTO reset_keep_nodes SELECT node_id FROM memory_aliases;
INSERT OR IGNORE INTO reset_keep_nodes SELECT a.node_id FROM memory_alias_postings p JOIN memory_aliases a ON a.alias_id=p.alias_id;
INSERT OR IGNORE INTO reset_keep_nodes SELECT node_id FROM memory_mentions;
INSERT OR IGNORE INTO reset_keep_nodes SELECT source_node_id FROM edges;
INSERT OR IGNORE INTO reset_keep_nodes SELECT target_node_id FROM edges;
INSERT OR IGNORE INTO reset_keep_nodes SELECT claim_node_id FROM edges WHERE claim_node_id IS NOT NULL;
INSERT OR IGNORE INTO reset_keep_nodes SELECT graph_ref_id FROM memory_chunk_graph_refs WHERE graph_ref_type='node';
"
    };
}

/// The canonical nodes of the kept nodes.
macro_rules! keep_parents {
    () => {
        "INSERT OR IGNORE INTO reset_keep_nodes WITH RECURSIVE parents(id) AS (SELECT id FROM reset_keep_nodes UNION SELECT n.canonical_node_id FROM memory_nodes n JOIN parents p ON p.id=n.id WHERE n.canonical_node_id IS NOT NULL) SELECT id FROM parents;
"
    };
}

/// The working tables [`PRUNE`] reads; the caller fills `reset_chunks`. The
/// spared tables hold rows to keep although nothing supports them.
pub(in crate::cognition::generation) const TEMP_TABLES: &str = "CREATE TEMP TABLE reset_chunks(id TEXT PRIMARY KEY); CREATE TEMP TABLE reset_sources(id TEXT PRIMARY KEY); CREATE TEMP TABLE reset_jobs(id TEXT PRIMARY KEY); CREATE TEMP TABLE reset_scope_sessions(id TEXT PRIMARY KEY); CREATE TEMP TABLE reset_spared_nodes(id TEXT PRIMARY KEY); CREATE TEMP TABLE reset_spared_edges(id TEXT PRIMARY KEY);";

/// Spares what nothing supports before anything is removed, so that [`PRUNE`]
/// removes only what loses its support through `reset_chunks`.
pub(in crate::cognition::generation) const SPARE_UNSUPPORTED: &str = concat!(
    "INSERT INTO reset_spared_edges SELECT edge_id FROM edges WHERE NOT (",
    edge_supported!(),
    "); CREATE TEMP TABLE reset_keep_nodes(id TEXT PRIMARY KEY);\n",
    keep_direct!(),
    keep_parents!(),
    "INSERT INTO reset_spared_nodes SELECT id FROM memory_nodes WHERE id NOT IN reset_keep_nodes;
DROP TABLE reset_keep_nodes;"
);

pub(in crate::cognition::generation) const NEXT_REVISION: &str =
    "UPDATE memory_state SET value=CAST(value AS INTEGER)+1 WHERE key='graph_revision';";

/// Removes the chunks in `reset_chunks` and everything only they support.
pub(in crate::cognition::generation) const PRUNE: &str = concat!(
    "
INSERT INTO reset_sources SELECT source_id FROM memory_chunk_sources WHERE episode_id IN reset_chunks;
INSERT INTO reset_jobs SELECT job_id FROM memory_projection_jobs WHERE episode_id IN reset_chunks;
DELETE FROM memory_source_terms WHERE source_key IN (SELECT id FROM memory_source_text WHERE source_id IN reset_sources);
DELETE FROM memory_source_text WHERE source_id IN reset_sources;
DELETE FROM memory_alias_postings WHERE alias_id IN (SELECT alias_id FROM memory_aliases WHERE source_id IN reset_sources);
DELETE FROM memory_aliases WHERE source_id IN reset_sources;
DELETE FROM memory_mentions WHERE source_id IN reset_sources;
DELETE FROM memory_evidence WHERE source_id IN reset_sources;
DELETE FROM edge_evidence WHERE chunk_source_id IN reset_sources;
DELETE FROM memory_chunk_graph_refs WHERE memory_chunk_id IN reset_chunks;
DELETE FROM edges WHERE NOT (",
    edge_supported!(),
    ") AND edge_id NOT IN reset_spared_edges;
CREATE TEMP TABLE reset_keep_nodes(id TEXT PRIMARY KEY);\n",
    keep_direct!(),
    "INSERT OR IGNORE INTO reset_keep_nodes SELECT id FROM reset_spared_nodes;\n",
    keep_parents!(),
    "DELETE FROM memory_alias_postings WHERE alias_id IN (SELECT alias_id FROM memory_aliases WHERE node_id NOT IN reset_keep_nodes);
DELETE FROM memory_aliases WHERE node_id NOT IN reset_keep_nodes;
DELETE FROM memory_mentions WHERE node_id NOT IN reset_keep_nodes;
DELETE FROM memory_claims WHERE node_id NOT IN reset_keep_nodes;
UPDATE memory_nodes SET canonical_node_id=NULL WHERE id NOT IN reset_keep_nodes;
DELETE FROM memory_nodes WHERE id NOT IN reset_keep_nodes;
UPDATE memory_nodes SET window_ref=NULL WHERE window_ref IN (SELECT window_ref FROM memory_projection_windows WHERE job_id IN reset_jobs);
UPDATE memory_nodes SET identity_history_job_id=NULL,identity_history_ref=NULL WHERE identity_history_job_id IN reset_jobs;
DELETE FROM memory_meaning_commits WHERE window_ref IN (SELECT window_ref FROM memory_projection_windows WHERE job_id IN reset_jobs);
DELETE FROM memory_projection_attempts WHERE job_id IN reset_jobs;
DELETE FROM memory_projection_windows WHERE job_id IN reset_jobs;
DELETE FROM memory_vector_units WHERE job_id IN reset_jobs OR (record_kind='node' AND owner_id NOT IN reset_keep_nodes);
DELETE FROM memory_projection_jobs WHERE job_id IN reset_jobs;
DELETE FROM memory_source_split_parents WHERE episode_id IN reset_chunks;
DELETE FROM memory_chunk_sources WHERE episode_id IN reset_chunks;
DELETE FROM memory_hot_cache_outcomes WHERE json_extract(receipt_json,'$.episode_id') IN reset_chunks;
DELETE FROM memory_chunks WHERE memory_chunk_id IN reset_chunks;
"
);
