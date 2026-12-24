//! The pinned extraction inputs of the windows that stay: they quote earlier
//! conversation and graph candidates.
use rusqlite::{Connection, params};
use std::collections::HashSet;

use super::{failed, graph};
use crate::cognition::{
    CognitionResult, extraction::ExtractInput, graph::meaning_input_hash, sources,
};

/// Whether one of the window's own sources names a deleted conversation, for
/// instance a lasting instruction given there.
macro_rules! said_there {
    () => {
        "EXISTS(SELECT 1 FROM json_each(w.input_json,'$.source_units') u \
         JOIN memory_chunk_sources s ON s.source_id=json_extract(u.value,'$.ref') \
         WHERE s.conversation_session_id IN (SELECT value FROM json_each(?1)))"
    };
}

/// A window that may be edited. A running one belongs to its job.
macro_rules! editable {
    () => {
        "w.state<>'running' AND w.input_json IS NOT NULL AND json_valid(w.input_json)"
    };
}

/// Whether some window still quotes around a source of these conversations.
pub(super) fn quoting(db: &Connection, conversations: &str) -> CognitionResult<bool> {
    let pinned: bool = db
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('memory_projection_windows') \
             WHERE name='input_json')",
            [],
            |row| row.get(0),
        )
        .map_err(failed)?;
    if !pinned {
        return Ok(false);
    }
    db.query_row(
        concat!(
            "SELECT EXISTS(SELECT 1 FROM memory_projection_windows w WHERE ",
            editable!(),
            " AND json_array_length(w.input_json,'$.context_units')>0 AND ",
            said_there!(),
            ")"
        ),
        [conversations],
        |row| row.get(0),
    )
    .map_err(failed)
}

/// The nodes before the prune.
pub(super) fn remember_nodes(db: &Connection) -> CognitionResult<()> {
    db.execute_batch("CREATE TEMP TABLE purge_nodes AS SELECT id FROM memory_nodes")
        .map_err(failed)
}

/// A window whose input quotes something the purge removes.
struct Quoting {
    window: String,
    said_there: bool,
    /// A pending window without saved work or a committed meaning is built
    /// again from what stays.
    rebuild: bool,
    input: String,
}

/// After the prune: drops the conversation context of windows said there, and
/// the candidates and evidence that are gone.
pub(super) fn scrub(db: &Connection, conversations: &str) -> CognitionResult<()> {
    db.execute_batch(
        "CREATE TEMP TABLE purge_gone AS SELECT id FROM purge_nodes \
         WHERE id NOT IN (SELECT id FROM memory_nodes)",
    )
    .map_err(failed)?;
    let windows = affected(db, conversations)?;
    if windows.is_empty() {
        return Ok(());
    }
    let gone: HashSet<String> = graph::strings(db, "SELECT id FROM purge_gone")?;
    let removed: HashSet<String> = graph::strings(db, "SELECT id FROM reset_sources")?;
    for window in windows {
        if window.rebuild {
            db.execute(
                "UPDATE memory_projection_windows SET input_json=NULL,input_sha256=NULL \
                 WHERE window_ref=?1",
                [&window.window],
            )
            .map_err(failed)?;
        } else {
            rewrite(db, &window, &gone, &removed)?;
        }
        db.execute(
            "UPDATE memory_projection_attempts SET recovery_request_json=json_remove(\
             recovery_request_json,'$.previous_input_json','$.next_input_json') \
             WHERE window_ref=?1 AND json_valid(recovery_request_json)",
            [&window.window],
        )
        .map_err(failed)?;
    }
    Ok(())
}

fn affected(db: &Connection, conversations: &str) -> CognitionResult<Vec<Quoting>> {
    let sql = concat!(
        "SELECT window_ref,said_there,rebuild,input_json FROM (SELECT w.window_ref,",
        said_there!(),
        " AND json_array_length(w.input_json,'$.context_units')>0 AS said_there,\
         w.state='pending' AND w.output_json IS NULL AND w.recovery_revision IS NULL \
           AND NOT EXISTS(SELECT 1 FROM memory_meaning_commits m \
             WHERE m.window_ref=w.window_ref) AS rebuild,\
         w.input_json,\
         EXISTS(SELECT 1 FROM json_each(w.input_json,'$.candidates') c \
           WHERE json_extract(c.value,'$.ref') IN (SELECT id FROM purge_gone)) \
         OR EXISTS(SELECT 1 FROM json_each(w.input_json,'$.candidates') c, \
           json_each(c.value,'$.evidence') e \
           WHERE json_extract(e.value,'$.ref') IN (SELECT id FROM reset_sources)) AS stale \
         FROM memory_projection_windows w WHERE ",
        editable!(),
        ") WHERE said_there OR stale"
    );
    db.prepare(sql)
        .map_err(failed)?
        .query_map([conversations], |row| {
            Ok(Quoting {
                window: row.get(0)?,
                said_there: row.get(1)?,
                rebuild: row.get(2)?,
                input: row.get(3)?,
            })
        })
        .map_err(failed)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(failed)
}

fn rewrite(
    db: &Connection,
    window: &Quoting,
    gone: &HashSet<String>,
    removed: &HashSet<String>,
) -> CognitionResult<()> {
    let mut input: ExtractInput = serde_json::from_str(&window.input).map_err(failed)?;
    if window.said_there {
        let before = meaning_input_hash(&input)?;
        input.context_units.clear();
        // A committed meaning still has to match its window's input; one that
        // already differed stays as it was.
        db.execute(
            "UPDATE memory_meaning_commits SET input_hash=?1 \
             WHERE window_ref=?2 AND input_hash=?3",
            params![meaning_input_hash(&input)?, window.window, before],
        )
        .map_err(failed)?;
    }
    input
        .candidates
        .retain(|candidate| !gone.contains(&candidate.ref_id));
    for candidate in &mut input.candidates {
        candidate
            .evidence
            .retain(|evidence| !removed.contains(&evidence.ref_id));
    }
    let value = serde_json::to_value(&input).map_err(failed)?;
    let json = butler_core::json::stringify(&value).map_err(failed)?;
    let sha = sources::projection_hash_for_graph(&("extract-input", &json))?;
    db.execute(
        "UPDATE memory_projection_windows SET input_json=?1,input_sha256=?2 WHERE window_ref=?3",
        params![json, sha, window.window],
    )
    .map(drop)
    .map_err(failed)
}
