//! Rows keyed by turn and by session, and the turns themselves.
use rusqlite::Connection;

use super::super::migration::table_exists;
use super::{PAGE, SqlitePurgeRepository, StorageError, StorageResult, ensure_idle, rows, texts};

pub(super) fn page(db: &Connection, sessions: &str, after: &str) -> StorageResult<Vec<String>> {
    texts(
        db,
        &format!(
            "SELECT turn_id FROM btcc_turns \
             WHERE session_id IN (SELECT value FROM json_each(?1)) AND turn_id>?2 \
             ORDER BY turn_id LIMIT {PAGE}"
        ),
        &[sessions, after],
    )
}

/// The named turns that no other session's turn row claims.
pub(super) fn owned(db: &Connection, sessions: &str, named: &str) -> StorageResult<Vec<String>> {
    texts(
        db,
        "SELECT value FROM json_each(?2) WHERE NOT EXISTS(SELECT 1 FROM btcc_turns t \
         WHERE t.turn_id=value AND t.session_id NOT IN (SELECT value FROM json_each(?1)))",
        &[sessions, named],
    )
}

/// Artifact ids at the two places a tool result records one.
pub(super) fn tool_outputs(
    db: &Connection,
    sessions: &str,
    turns: &str,
) -> StorageResult<Vec<String>> {
    let removable = rows::removable_calls(db)?;
    let mut outputs = Vec::new();
    for path in [
        "$.butler_tool_artifact.id",
        "$.output.butler_tool_artifact.id",
    ] {
        outputs.extend(texts(
            db,
            &format!(
                "SELECT json_extract(CASE WHEN json_valid(result_json) THEN result_json END,?3) \
                 FROM btcc_guided_tool_calls \
                 WHERE turn_id IN (SELECT value FROM json_each(?2)) AND {removable}"
            ),
            &[sessions, turns, path],
        )?);
    }
    Ok(outputs)
}

/// Everything keyed by a chunk of turn ids.
pub(super) async fn delete_records_of_turns(
    purge: &SqlitePurgeRepository,
    sessions: &str,
    turns: &str,
) -> StorageResult<()> {
    loop {
        let (sessions, turns) = (sessions.to_owned(), turns.to_owned());
        let changed = purge
            .transaction(move |tx| delete_tool_calls(tx, &sessions, &turns))
            .await?;
        if changed == 0 {
            break;
        }
    }
    loop {
        let (sessions, turns) = (sessions.to_owned(), turns.to_owned());
        let changed = purge
            .transaction(move |tx| rows::delete_bindings(tx, &sessions, &turns))
            .await?;
        if changed == 0 {
            break;
        }
    }
    delete_payloads(purge, turns).await?;
    for table in rows::TURN_TABLES {
        delete_keyed(purge, *table, turns).await?;
    }
    Ok(())
}

/// A turn closed as undeliverable names its answer only in its outbox row, so
/// the record goes while that row is still there.
async fn delete_payloads(purge: &SqlitePurgeRepository, turns: &str) -> StorageResult<()> {
    let turns = turns.to_owned();
    purge
        .transaction(move |tx| {
            tx.execute(
                "DELETE FROM btcc_records WHERE kind='final_payload' AND record_id IN (\
                 SELECT payload_id FROM btcc_delivery_outbox \
                 WHERE turn_id IN (SELECT value FROM json_each(?1)))",
                [turns],
            )
            .map(drop)
            .map_err(StorageError::sqlite)
        })
        .await
}

async fn delete_keyed(
    purge: &SqlitePurgeRepository,
    table: rows::Keyed,
    ids: &str,
) -> StorageResult<()> {
    loop {
        let ids = ids.to_owned();
        let changed = purge
            .transaction(move |tx| rows::delete_by(tx, table, &ids))
            .await?;
        if changed == 0 {
            return Ok(());
        }
    }
}

fn delete_tool_calls(db: &Connection, sessions: &str, turns: &str) -> StorageResult<usize> {
    let removable = rows::removable_calls(db)?;
    let changed = db
        .execute(
            &format!(
                "DELETE FROM btcc_guided_tool_calls WHERE rowid IN (\
                 SELECT rowid FROM btcc_guided_tool_calls \
                 WHERE turn_id IN (SELECT value FROM json_each(?2)) AND {removable} LIMIT {PAGE})"
            ),
            [sessions, turns],
        )
        .map_err(StorageError::sqlite)?;
    // Freed rowids are reused; Canon must read them again.
    if changed > 0 && table_exists(db, "canon_cursors").map_err(StorageError::sqlite)? {
        db.execute(
            "UPDATE canon_cursors SET value=min(value,\
             (SELECT COALESCE(max(rowid),0) FROM btcc_guided_tool_calls)) \
             WHERE name='link_reconcile'",
            [],
        )
        .map_err(StorageError::sqlite)?;
    }
    Ok(changed)
}

pub(super) async fn delete_session_rows(
    purge: &SqlitePurgeRepository,
    sessions: &str,
) -> StorageResult<()> {
    // Blockers of shared Work belong to that Work.
    let blockers = format!(
        "DELETE FROM btcc_guided_work_effect_blockers WHERE rowid IN (\
         SELECT rowid FROM btcc_guided_work_effect_blockers \
         WHERE session_id IN (SELECT value FROM json_each(?1)) \
         AND (work_id IS NULL OR work_id NOT IN ({})) LIMIT {PAGE})",
        rows::SHARED_WORKS
    );
    purge
        .delete_all(blockers, vec![sessions.to_owned()])
        .await?;
    for table in rows::SESSION_TABLES {
        delete_keyed(purge, *table, sessions).await?;
    }
    for sql in [
        "DELETE FROM btcc_context_documents WHERE rowid IN (\
         SELECT rowid FROM btcc_context_documents WHERE scope_kind='session' \
         AND scope_id IN (SELECT value FROM json_each(?1)) LIMIT 256)",
        "DELETE FROM btcc_admission_claims WHERE rowid IN (\
         SELECT c.rowid FROM btcc_admission_claims c \
         JOIN btcc_inbound_inbox i ON i.inbox_id=c.inbox_id \
         WHERE i.session_id IN (SELECT value FROM json_each(?1)) LIMIT 256)",
        "DELETE FROM btcc_inbound_inbox WHERE rowid IN (\
         SELECT rowid FROM btcc_inbound_inbox \
         WHERE session_id IN (SELECT value FROM json_each(?1)) LIMIT 256)",
        "DELETE FROM btcc_messages WHERE rowid IN (\
         SELECT rowid FROM btcc_messages \
         WHERE session_id IN (SELECT value FROM json_each(?1)) LIMIT 256)",
    ] {
        purge
            .delete_all(sql.to_owned(), vec![sessions.to_owned()])
            .await?;
    }
    Ok(())
}

/// The turn rows of a chunk and the records only they refer to, together.
pub(super) async fn delete_turns(
    purge: &SqlitePurgeRepository,
    sessions: &str,
    turns: &str,
) -> StorageResult<()> {
    let (sessions, turns) = (sessions.to_owned(), turns.to_owned());
    purge
        .transaction(move |tx| {
            ensure_idle(tx, &sessions)?;
            const DOOMED: &str = "FROM btcc_turns \
                WHERE turn_id IN (SELECT value FROM json_each(?2)) \
                AND session_id IN (SELECT value FROM json_each(?1))";
            let records = texts(
                tx,
                &format!(
                    "SELECT admission_snapshot_ref {DOOMED} UNION \
                     SELECT json_extract(CASE WHEN json_valid(final_payload_json) \
                     THEN final_payload_json END,'$.ref.id') {DOOMED}"
                ),
                &[&sessions, &turns],
            )?;
            tx.execute(&format!("DELETE {DOOMED}"), [&sessions, &turns])
                .map_err(StorageError::sqlite)?;
            // Identical admissions share one record.
            tx.execute(
                "DELETE FROM btcc_records \
                 WHERE record_id IN (SELECT value FROM json_each(?1)) \
                 AND NOT EXISTS(SELECT 1 FROM btcc_turns t \
                   WHERE t.admission_snapshot_ref=btcc_records.record_id)",
                [super::json(&records)?],
            )
            .map_err(StorageError::sqlite)?;
            Ok(())
        })
        .await
}
