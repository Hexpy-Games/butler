use rusqlite::{Connection, OptionalExtension, params};

use super::requested::{note_read, requested_by_user};
use super::{ToolJournalFinish, ToolJournalStart};
use crate::btcc::StorageCode;
use crate::btcc::identity::digest;
use crate::btcc::storage::common::{canonical_json, document_json, error, json, stringify};
use crate::btcc::storage::{StorageError, StorageResult};

pub(super) fn start(
    db: &Connection,
    input: &ToolJournalStart,
    clock: &dyn Fn() -> String,
) -> StorageResult<()> {
    let arguments_json = document_json(&input.arguments)?;
    let started_at = clock();
    db.execute(
        "INSERT OR IGNORE INTO btcc_guided_tool_calls
        (call_id,turn_id,tool_name,raw_arguments,arguments_json,turn_sequence,status,started_at)
        SELECT ?1,?2,?3,?4,?5,COALESCE(MAX(turn_sequence),0)+1,'started',?6
        FROM btcc_guided_tool_calls WHERE turn_id=?2",
        params![
            input.call_id,
            input.turn_id,
            input.tool_name,
            input.raw_arguments,
            arguments_json,
            started_at
        ],
    )
    .map_err(StorageError::sqlite)?;
    let current = db
        .query_row(
            "SELECT turn_id,tool_name,arguments_json FROM btcc_guided_tool_calls WHERE call_id=?1",
            [&input.call_id],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                ))
            },
        )
        .optional()
        .map_err(StorageError::sqlite)?;
    if let Some((turn_id, tool_name, stored)) = current {
        // Compare NFC identities: earlier builds stored arguments NFC-normalized.
        let stored = canonical_json(&json(&stored, StorageCode::ToolJournalJsonInvalid)?)?;
        if turn_id == input.turn_id
            && tool_name == input.tool_name
            && stored == canonical_json(&input.arguments)?
        {
            return Ok(());
        }
    }
    Err(error(
        StorageCode::GuidedToolCallIdentityConflict,
        "Guided tool call identity conflict",
    ))
}

const FINISH: &str = "UPDATE btcc_guided_tool_calls SET status=?1,result_json=?2,result_sha256=?3,
        changed_files_json=?4,error_code=?5,finished_at=?6,
        external_content=CASE WHEN external_content=1 THEN 1 ELSE ?7 END
        WHERE call_id=?8 AND status IN ('started','awaiting_authority')
        RETURNING turn_id,external_content IS 1 OR json_type(result_json,'$.read_outside') IS 'true'";

pub(super) fn finish(
    db: &mut Connection,
    input: ToolJournalFinish,
    clock: &dyn Fn() -> String,
) -> StorageResult<()> {
    let result_json = input
        .result
        .as_ref()
        .map(butler_core::json::JsonDocument::as_str);
    let result_sha256 = result_json.map(digest);
    let changed_files_json = input
        .changed_files
        .filter(|files| !files.is_empty())
        .map(serde_json::Value::Array)
        .as_ref()
        .map(stringify)
        .transpose()?;
    let finished_at = clock();
    let tx = db.transaction().map_err(StorageError::sqlite)?;
    let updated = tx
        .query_row(
            FINISH,
            params![
                input.status.as_str(),
                result_json,
                result_sha256,
                changed_files_json,
                input.error_code,
                finished_at,
                input.external_content,
                input.call_id
            ],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, bool>(1)?)),
        )
        .optional()
        .map_err(StorageError::sqlite)?;
    if let Some((turn_id, read_outside)) = updated {
        if read_outside {
            note_read(&tx, &turn_id)?;
        }
        if input.opened_outside {
            // A turn the user asked for keeps working unmarked. Only readers of its Work records use this note.
            let path = if requested_by_user(&tx, &turn_id)? {
                "$.openedForUser"
            } else {
                "$.openedOutside"
            };
            tx.execute(
                "UPDATE btcc_turns SET context_json=json_set(context_json,?2,json('true'))
                 WHERE turn_id=?1",
                params![turn_id, path],
            )
            .map_err(StorageError::sqlite)?;
        }
        return tx.commit().map_err(StorageError::sqlite);
    }
    let current = tx.query_row(
        "SELECT status,result_json,changed_files_json,error_code FROM btcc_guided_tool_calls WHERE call_id=?1",
        [&input.call_id],
        |row| Ok((row.get::<_, String>(0)?,row.get::<_, Option<String>>(1)?,row.get::<_, Option<String>>(2)?,row.get::<_, Option<String>>(3)?)),
    ).optional().map_err(StorageError::sqlite)?;
    if let Some((status, result, files, error_code)) = current
        && status == input.status.as_str()
    {
        if result.as_deref() != result_json
            || files != changed_files_json
            || error_code != input.error_code
        {
            butler_core::diagnostic!(
                "warning: completed tool result content mismatch for {}",
                input.call_id
            );
        }
        return tx.commit().map_err(StorageError::sqlite);
    }
    Err(error(
        StorageCode::GuidedToolResultIdentityConflict,
        "Guided tool result identity conflict",
    ))
}

/// Marks a call whose result will bring in outside content, ahead of `finish`.
pub(super) fn mark_external(db: &Connection, turn_id: &str, call_id: &str) -> StorageResult<()> {
    db.execute(
        "UPDATE btcc_guided_tool_calls SET external_content=1 WHERE turn_id=?1 AND call_id=?2",
        params![turn_id, call_id],
    )
    .map_err(StorageError::sqlite)?;
    Ok(())
}
