//! The pinned extraction inputs of the windows that stay: they quote earlier
//! conversation and graph candidates.
use rusqlite::{Connection, params};
use serde_json::Value;
use std::collections::HashSet;

use super::failed;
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

/// A window whose input can be read.
macro_rules! quotable {
    () => {
        "w.input_json IS NOT NULL AND json_valid(w.input_json)"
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
            quotable!(),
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

/// After the prune: records every window that quotes something removed, then
/// edits those that no job is running.
pub(super) fn scrub(db: &Connection, conversations: &str) -> CognitionResult<()> {
    record(db, conversations)?;
    edit_recorded(db)
}

/// The record outlives this attempt: what the prune removed cannot be told
/// apart later.
fn record(db: &Connection, conversations: &str) -> CognitionResult<()> {
    db.execute_batch(concat!(
        "CREATE TEMP TABLE purge_gone AS SELECT id FROM purge_nodes \
           WHERE id NOT IN (SELECT id FROM memory_nodes);
         INSERT OR IGNORE INTO memory_purge_pending \
           SELECT 'window',w.window_ref FROM memory_projection_windows w WHERE ",
        quotable!(),
        " AND (EXISTS(SELECT 1 FROM json_each(w.input_json,'$.candidates') c \
             WHERE json_extract(c.value,'$.ref') IN (SELECT id FROM purge_gone)) \
           OR EXISTS(SELECT 1 FROM json_each(w.input_json,'$.candidates') c, \
             json_each(c.value,'$.evidence') e \
             WHERE json_extract(e.value,'$.ref') IN (SELECT id FROM reset_sources)))"
    ))
    .map_err(failed)?;
    db.execute(
        concat!(
            "INSERT OR IGNORE INTO memory_purge_pending \
             SELECT 'said',w.window_ref FROM memory_projection_windows w WHERE ",
            quotable!(),
            " AND json_array_length(w.input_json,'$.context_units')>0 AND ",
            said_there!()
        ),
        [conversations],
    )
    .map(drop)
    .map_err(failed)
}

/// A recorded window whose job is not running.
struct Recorded {
    window: String,
    said_there: bool,
    /// A pending window without saved work or a committed meaning is built
    /// again from what stays.
    rebuild: bool,
    input: String,
}

/// Edits the recorded windows and forgets them. A running one belongs to its
/// job and stays recorded; one that is gone is forgotten.
pub(super) fn edit_recorded(db: &Connection) -> CognitionResult<()> {
    for window in recorded(db)? {
        if window.rebuild {
            db.execute(
                "UPDATE memory_projection_windows SET input_json=NULL,input_sha256=NULL \
                 WHERE window_ref=?1",
                [&window.window],
            )
            .map_err(failed)?;
        } else {
            rewrite(db, &window)?;
        }
        db.execute(
            "UPDATE memory_projection_attempts SET recovery_request_json=json_remove(\
             recovery_request_json,'$.previous_input_json','$.next_input_json') \
             WHERE window_ref=?1 AND json_valid(recovery_request_json)",
            [&window.window],
        )
        .map_err(failed)?;
    }
    db.execute(
        "DELETE FROM memory_purge_pending WHERE kind IN ('window','said') AND id NOT IN \
         (SELECT window_ref FROM memory_projection_windows \
          WHERE state='running' AND input_json IS NOT NULL)",
        [],
    )
    .map(drop)
    .map_err(failed)
}

fn recorded(db: &Connection) -> CognitionResult<Vec<Recorded>> {
    let sql = concat!(
        "SELECT w.window_ref,\
         EXISTS(SELECT 1 FROM memory_purge_pending p WHERE p.kind='said' AND p.id=w.window_ref),\
         w.state='pending' AND w.output_json IS NULL AND w.recovery_revision IS NULL \
           AND NOT EXISTS(SELECT 1 FROM memory_meaning_commits m \
             WHERE m.window_ref=w.window_ref),\
         w.input_json FROM memory_projection_windows w \
         WHERE w.state<>'running' AND w.window_ref IN \
           (SELECT id FROM memory_purge_pending WHERE kind IN ('window','said')) AND ",
        quotable!()
    );
    db.prepare(sql)
        .map_err(failed)?
        .query_map([], |row| {
            Ok(Recorded {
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

/// The refs of `input` that the graph no longer holds.
fn missing(db: &Connection, sql: &str, input: &str) -> CognitionResult<HashSet<String>> {
    db.prepare_cached(sql)
        .map_err(failed)?
        .query_map([input], |row| row.get(0))
        .map_err(failed)?
        .collect::<Result<_, _>>()
        .map_err(failed)
}

fn rewrite(db: &Connection, window: &Recorded) -> CognitionResult<()> {
    let gone = missing(
        db,
        "SELECT json_extract(c.value,'$.ref') FROM json_each(?1,'$.candidates') c \
         WHERE json_extract(c.value,'$.ref') NOT IN (SELECT id FROM memory_nodes)",
        &window.input,
    )?;
    let removed = missing(
        db,
        "SELECT json_extract(e.value,'$.ref') FROM json_each(?1,'$.candidates') c, \
         json_each(c.value,'$.evidence') e WHERE NOT EXISTS(SELECT 1 FROM memory_chunk_sources s \
         WHERE s.source_id=json_extract(e.value,'$.ref'))",
        &window.input,
    )?;
    if gone.is_empty() && removed.is_empty() && !window.said_there {
        return Ok(());
    }
    let mut input: ExtractInput = serde_json::from_str(&window.input).map_err(failed)?;
    let mut unquoted = removed.clone();
    if window.said_there {
        unquoted.extend(input.context_units.iter().map(|unit| unit.ref_id.clone()));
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
    if !unquoted.is_empty() {
        unquote(db, &window.window, &unquoted)?;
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

/// Takes the quotes of removed sources out of what the window produced and
/// planned.
fn unquote(db: &Connection, window: &str, removed: &HashSet<String>) -> CognitionResult<()> {
    for (table, column) in [
        ("memory_projection_windows", "output_json"),
        ("memory_projection_windows", "normalized_plan_json"),
        ("memory_meaning_commits", "output_json"),
        ("memory_meaning_commits", "plan_json"),
        ("memory_projection_attempts", "output_json"),
    ] {
        let stored = db
            .prepare(&format!(
                "SELECT rowid,{column} FROM {table} \
                 WHERE window_ref=?1 AND {column} IS NOT NULL"
            ))
            .map_err(failed)?
            .query_map([window], |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
            })
            .map_err(failed)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(failed)?;
        for (row, json) in stored {
            let Ok(mut value) = serde_json::from_str::<Value>(&json) else {
                continue;
            };
            if drop_quotes(&mut value, removed) {
                db.execute(
                    &format!("UPDATE {table} SET {column}=?1 WHERE rowid=?2"),
                    params![butler_core::json::stringify(&value).map_err(failed)?, row],
                )
                .map_err(failed)?;
            }
        }
    }
    Ok(())
}

/// Drops every object quoting a removed source from every array.
fn drop_quotes(value: &mut Value, removed: &HashSet<String>) -> bool {
    match value {
        Value::Array(items) => {
            let before = items.len();
            // Model output names a source `unit_ref`, a plan `sourceId`.
            items.retain(|item| {
                !["unit_ref", "sourceId"].iter().any(|key| {
                    item[key]
                        .as_str()
                        .is_some_and(|source| removed.contains(source))
                })
            });
            let dropped = items.len() != before;
            items.iter_mut().fold(dropped, |changed, item| {
                drop_quotes(item, removed) | changed
            })
        }
        Value::Object(fields) => fields.values_mut().fold(false, |changed, field| {
            drop_quotes(field, removed) | changed
        }),
        _ => false,
    }
}
