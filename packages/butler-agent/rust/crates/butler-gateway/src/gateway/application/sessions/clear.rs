//! Archive the general channel's conversation while retaining its permanent identity.
use super::{identity::runtime_hint, read};
use crate::gateway::application::{
    AppApplication, AppIdentityClock, AppStorageError, app_error, events,
};
use crate::gateway::{AppEventEnvelope, GatewayApplicationError};
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use std::{sync::Arc, time::Duration};

const CLEAR_SETTLE_HANG: Duration = Duration::from_secs(30);

impl AppApplication {
    pub(crate) async fn clear_general_owned(
        &self,
        title: String,
    ) -> Result<Value, GatewayApplicationError> {
        let _guard = self.space_mutations.lock_relocation("general").await?;
        self.recover_output_transfers().await?;
        let hint = self.runtime_hint("general").await?;
        let deadline = tokio::time::Instant::now() + CLEAR_SETTLE_HANG;
        let changed = Arc::new(tokio::sync::Notify::new());
        let wake = changed.clone();
        let _subscription = self
            .subscribers
            .subscribe(Arc::new(move |_| wake.notify_one()));
        let _ = self.stop_session_work("general", true).await;
        self.dependencies
            .authority_handoff
            .close_self_session(hint.clone(), "session_cleared".into())
            .await?;
        loop {
            if tokio::time::Instant::now() >= deadline {
                tracing::error!(runtime = %hint, "General clear: stopped work did not settle");
                return Err(GatewayApplicationError::internal());
            }
            let _ = self.stop_app_turns("general").await;
            if self
                .storage
                .read(general_settled)
                .await
                .map_err(app_error)?
            {
                self.dependencies
                    .authority_handoff
                    .close_self_session(hint.clone(), "session_cleared".into())
                    .await?;
                self.projection.refresh("general".to_owned()).await?;
                let title = title.clone();
                let clock = self.dependencies.identity_clock.clone();
                match self
                    .storage
                    .exclusive(move |db| Ok(clear(db, &title, clock.as_ref())))
                    .await
                    .map_err(app_error)??
                {
                    Some((result, event)) => {
                        self.recover_output_transfers().await?;
                        events::publish(&self.subscribers, &event);
                        return Ok(result);
                    }
                    None => continue,
                }
            }
            if tokio::time::timeout_at(deadline, changed.notified())
                .await
                .is_err()
            {
                tracing::error!(runtime = %hint, "General clear: stopped work did not settle");
                return Err(GatewayApplicationError::internal());
            }
        }
    }
}

fn clear(
    db: &mut Connection,
    title: &str,
    clock: &dyn AppIdentityClock,
) -> Result<Option<(Value, AppEventEnvelope)>, GatewayApplicationError> {
    let total = std::time::Instant::now();
    let tx = db
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(sql_error)?;
    if !general_settled(&tx).map_err(app_error)? {
        return Ok(None);
    }
    let transfer_pending: bool = tx
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM app_session_context_gate WHERE session_id='general')",
            [],
            |row| row.get(0),
        )
        .map_err(sql_error)?;
    if transfer_pending {
        return Err(GatewayApplicationError::Public {
            status: 409,
            code: "output_transfer_pending".into(),
            message: "아티팩트를 옮기는 중입니다. 잠시 후 다시 시도해 주세요.".into(),
            source: None,
        });
    }
    let archived_id = format!("general-archive-{}", clock.new_uuid());
    let fresh_hint = crate::gateway::app_session_hint(&format!("general-{}", clock.new_uuid()));
    let phase = std::time::Instant::now();
    let old_hint = runtime_hint(&tx, "general").map_err(app_error)?;
    profile_read("SELECT runtime hint", phase);
    let now = clock.now_iso();
    timed_execute(&tx, "INSERT INTO chats(id,title,kind,project_id,conversation_session_id,runtime_session_hint,pinned,archived,created_at,updated_at) SELECT ?1,?2,kind,project_id,conversation_session_id,NULL,0,1,created_at,?3 FROM chats WHERE id='general'", params![archived_id,title,now]).map_err(sql_error)?;
    timed_execute(&tx, "INSERT INTO app_general_history(archive_id,first_rowid,last_rowid) SELECT ?1,COALESCE((SELECT MAX(last_rowid) FROM app_general_history),0)+1,(SELECT COALESCE(MAX(rowid),0) FROM messages WHERE chat_id='general') WHERE EXISTS(SELECT 1 FROM messages WHERE chat_id='general' AND rowid>COALESCE((SELECT MAX(last_rowid) FROM app_general_history),0))", [&archived_id]).map_err(sql_error)?;
    timed_execute(&tx, "UPDATE session_queued_messages SET state='deleted',claim_id=NULL,claim_owner=NULL,claimed_at=NULL,lease_expires_at=NULL,updated_at=?1 WHERE chat_id='general' AND (state='queued' OR (state='dispatching' AND turn_id IS NULL))", [&now]).map_err(sql_error)?;
    timed_execute(&tx, "UPDATE app_initiated_messages SET state='withdrawn',posting=0 WHERE chat_id='general' AND kind='work_result' AND state='held'", []).map_err(sql_error)?;
    transfer_history(&tx, &archived_id)?;
    timed_execute(&tx, "UPDATE chats SET conversation_session_id=NULL,runtime_session_hint=?1,updated_at=?2 WHERE id='general'", params![fresh_hint,now]).map_err(sql_error)?;
    timed_execute(
        &tx,
        "UPDATE chats SET runtime_session_hint=?1 WHERE id=?2",
        params![old_hint, archived_id],
    )
    .map_err(sql_error)?;
    timed_execute(&tx, "INSERT INTO app_work_monitor(chat_id,runtime_session_id,summary,artifacts_json) VALUES('general',?1,NULL,'[]')", [&fresh_hint]).map_err(sql_error)?;
    finish_clear(tx, &archived_id, &now, total).map(Some)
}

fn general_settled(db: &Connection) -> Result<bool, AppStorageError> {
    db.query_row(
        "SELECT NOT EXISTS(SELECT 1 FROM turns WHERE chat_id='general' AND state NOT IN ('delivered','cancelled','failed','runtime_fault'))",
        [],
        |row| row.get(0),
    )
    .map_err(AppStorageError::sqlite)
}

fn finish_clear(
    tx: rusqlite::Transaction<'_>,
    archived_id: &str,
    now: &str,
    total: std::time::Instant,
) -> Result<(Value, AppEventEnvelope), GatewayApplicationError> {
    let phase = std::time::Instant::now();
    let session = read::session(&tx, "general").map_err(app_error)?;
    profile_read("SELECT general summary", phase);
    let phase = std::time::Instant::now();
    let archived = read::session(&tx, archived_id).map_err(app_error)?;
    profile_read("SELECT archive summary", phase);
    let phase = std::time::Instant::now();
    let event = events::append_unpublished(
        &tx,
        "session.cleared",
        None,
        butler_core::json::json_object!({"session":session,"archived_session":archived}),
        now,
    )
    .map_err(app_error)?;
    profile_read("INSERT session.cleared event", phase);
    let commit = std::time::Instant::now();
    tx.commit().map_err(sql_error)?;
    if profiling() {
        butler_core::diagnostic!(
            "CLEAR-PROFILE commit ms={:.3} total_ms={:.3}",
            commit.elapsed().as_secs_f64() * 1000.0,
            total.elapsed().as_secs_f64() * 1000.0
        );
    }
    Ok((
        json!({"session":session,"archived_session":archived,"event_id":event.id}),
        event,
    ))
}

fn transfer_history(db: &Connection, archived: &str) -> Result<(), GatewayApplicationError> {
    // Preserve message rowids and FTS text. Attachments, progress and outputs are
    // owned through unchanged message/turn ids; the transcript stays at its canonical path.
    // Dedup receipts are keyed by action id and terminal projections by turn id.
    // Their chat_id is creation provenance, not a routing/ownership key.
    // Runtime ownership resolves through the rotated hint; do not rewrite history.
    for (table, column) in [
        ("app_space_topics", "session_id"),
        ("turns", "chat_id"),
        ("session_queued_messages", "chat_id"),
        ("session_queue_pauses", "chat_id"),
        ("app_transcript_projection_checkpoints", "chat_id"),
        ("app_transport_projection_staged_outbounds", "chat_id"),
    ] {
        timed_execute(
            db,
            &format!("UPDATE {table} SET {column}=?1 WHERE {column}='general'"),
            [archived],
        )
        .map_err(sql_error)?;
    }
    // Retry is bound to the session the turn ran in, so archived failures are final.
    timed_execute(
        db,
        "UPDATE turns SET retryable=0 WHERE chat_id=?1 AND retryable=1",
        [archived],
    )
    .map_err(sql_error)?;
    timed_execute(db, "UPDATE messages SET retryable=0 WHERE chat_id='general' AND retryable=1 AND rowid BETWEEN (SELECT first_rowid FROM app_general_history WHERE archive_id=?1) AND (SELECT last_rowid FROM app_general_history WHERE archive_id=?1)", [archived]).map_err(sql_error)?;
    timed_execute(db, "UPDATE message_files SET owner_session_id=?1 WHERE owner_session_id='general' AND EXISTS(SELECT 1 FROM messages m JOIN app_general_history h ON h.archive_id=?1 WHERE m.id=message_files.message_id AND m.rowid BETWEEN h.first_rowid AND h.last_rowid)", [archived]).map_err(sql_error)?;
    timed_execute(
        db,
        "INSERT INTO app_output_transfers(archive_id) VALUES(?1)",
        [archived],
    )
    .map_err(sql_error)?;
    // Existing relocation admission blocks publication until cross-store recovery completes.
    timed_execute(db, "INSERT INTO app_session_context_gate(session_id,owner_kind,owner_id) VALUES('general','relocate',?1)", [archived]).map_err(sql_error)?;
    timed_execute(db,
        "UPDATE app_automation_runs SET target_session_id=?1 WHERE target_session_id='general' AND (EXISTS(SELECT 1 FROM turns WHERE id=app_automation_runs.turn_id AND chat_id=?1) OR EXISTS(SELECT 1 FROM session_queued_messages WHERE id=app_automation_runs.queued_message_id AND chat_id=?1))",
        [archived],
    ).map_err(sql_error)?;
    // The monitor facts have unchanged content. Move their parent instead of
    // hydrating every historical message under the SQLite write reservation.
    timed_execute(
        db,
        "UPDATE app_work_monitor SET chat_id=?1 WHERE chat_id='general'",
        [archived],
    )
    .map_err(sql_error)?;
    timed_execute(
        db,
        "DELETE FROM app_work_monitor_dirty WHERE chat_id=?1 OR chat_id='general'",
        [archived],
    )
    .map_err(sql_error)?;
    Ok(())
}
fn sql_error(error: rusqlite::Error) -> GatewayApplicationError {
    app_error(AppStorageError::sqlite(error))
}

fn timed_execute(
    db: &Connection,
    sql: &str,
    values: impl rusqlite::Params,
) -> rusqlite::Result<usize> {
    let start = std::time::Instant::now();
    let result = db.execute(sql, values);
    if profiling() {
        butler_core::diagnostic!(
            "CLEAR-PROFILE rows={} ms={:.3} sql={sql}",
            result.as_ref().copied().unwrap_or_default(),
            start.elapsed().as_secs_f64() * 1000.0
        );
    }
    result
}

fn profile_read(sql: &str, start: std::time::Instant) {
    if profiling() {
        butler_core::diagnostic!(
            "CLEAR-PROFILE rows=1 ms={:.3} sql={sql}",
            start.elapsed().as_secs_f64() * 1000.0
        );
    }
}

fn profiling() -> bool {
    std::env::var_os("BUTLER_CLEAR_PROFILE").is_some()
}
