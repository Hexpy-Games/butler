use butler_turn::conversation::conversation_session_id_for_durable_session;
use rusqlite::{Connection, OptionalExtension, params};

use super::{AppendSessionImport, BeginSessionImport, FinishSessionImport, SessionImportResult};
use crate::gateway::{
    AppChatKind, AppCreateSessionInput,
    application::{
        AppIdentityClock, AppStorageError, EventSubscribers, events, sessions,
        storage::AppStorageCode,
    },
};

pub(super) fn begin(
    db: &mut Connection,
    input: BeginSessionImport,
    clock: &dyn AppIdentityClock,
    subscribers: &EventSubscribers,
) -> Result<String, AppStorageError> {
    let tx = db.savepoint().map_err(AppStorageError::sqlite)?;
    if let Some(project_id) = &input.project_id {
        let active: bool = tx
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM projects WHERE id=?1 AND archived=0)",
                [project_id],
                |row| row.get(0),
            )
            .map_err(AppStorageError::sqlite)?;
        if !active {
            return Err(AppStorageError::new(
                AppStorageCode::ProjectNotFound,
                "Project not found.",
            ));
        }
    }
    let kind = if input.project_id.is_some() {
        AppChatKind::Project
    } else {
        AppChatKind::Chat
    };
    let session = sessions::create_branch_session(
        &tx,
        subscribers,
        &AppCreateSessionInput {
            kind,
            title: input.title,
            project_id: input.project_id,
            ..AppCreateSessionInput::default()
        },
        clock,
    )?;
    let conversation_id = conversation_session_id_for_durable_session(&session.session_hint);
    tx.execute(
        "UPDATE chats SET created_at=?2,updated_at=?3,conversation_session_id=?4 WHERE id=?1",
        params![
            session.id,
            input.created_at,
            input.updated_at,
            conversation_id
        ],
    )
    .map_err(AppStorageError::sqlite)?;
    tx.execute(
        "UPDATE app_space_nodes AS n SET position=(
            SELECT COALESCE(MAX(s.position),-1)+1 FROM app_space_nodes s
            WHERE s.parent_key IS n.parent_key AND s.node_key<>n.node_key
         ),revision=revision+1 WHERE n.session_id=?1",
        [&session.id],
    )
    .map_err(AppStorageError::sqlite)?;
    tx.execute(
        "INSERT INTO app_agent_session_imports(chat_id,run_id,agent,source_session_id,state,imported_at)
         VALUES(?1,?2,?3,?4,'pending',?5)",
        params![session.id,input.run_id,input.agent,input.source_session_id,clock.now_iso()],
    ).map_err(AppStorageError::sqlite)?;
    tx.commit().map_err(AppStorageError::sqlite)?;
    Ok(session.id)
}

pub(super) fn append(
    db: &mut Connection,
    input: AppendSessionImport,
) -> Result<bool, AppStorageError> {
    let tx = db.savepoint().map_err(AppStorageError::sqlite)?;
    let pending = tx
        .query_row(
            "SELECT i.through_rowid,c.conversation_session_id
         FROM app_agent_session_imports i JOIN chats c ON c.id=i.chat_id
         WHERE i.chat_id=?1 AND i.state='pending'",
            [&input.chat_id],
            |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?)),
        )
        .optional()
        .map_err(AppStorageError::sqlite)?;
    let Some((mut through, session)) = pending else {
        return Ok(false);
    };

    let mut turns = 0_i64;
    for turn in input.turns {
        for (role, text, status, at) in [
            ("user", turn.user, "sent", &turn.started_at),
            ("assistant", turn.assistant, "delivered", &turn.completed_at),
        ] {
            if !text.is_empty() {
                through = tx.query_row(
                    "INSERT INTO messages(id,chat_id,turn_id,conversation_session_id,conversation_turn_id,
                     conversation_message_id,role,text,status,created_at,updated_at)
                     VALUES(?1,?2,?3,?4,?3,?1,?5,?6,?7,?8,?8) RETURNING rowid",
                    params![format!("{}:{role}", turn.id),input.chat_id,turn.id,session,role,text,status,at],
                    |row| row.get(0),
                ).map_err(AppStorageError::sqlite)?;
            }
        }
        turns += 1;
    }
    tx.execute(
        "UPDATE app_agent_session_imports SET through_rowid=?2,turns=turns+?3 WHERE chat_id=?1",
        params![input.chat_id, through, turns],
    )
    .map_err(AppStorageError::sqlite)?;
    tx.commit().map_err(AppStorageError::sqlite)?;
    Ok(true)
}

pub(super) fn finish(
    db: &mut Connection,
    input: &FinishSessionImport,
    clock: &dyn AppIdentityClock,
    subscribers: &EventSubscribers,
) -> Result<bool, AppStorageError> {
    let tx = db.savepoint().map_err(AppStorageError::sqlite)?;
    let changed = tx.execute(
        "UPDATE app_agent_session_imports SET state='ready',summary=?2 WHERE chat_id=?1 AND state='pending'",
        params![input.chat_id,input.summary],
    ).map_err(AppStorageError::sqlite)?;
    if changed == 0 {
        return Ok(false);
    }
    tx.execute(
        "INSERT INTO app_session_reads(chat_id,read_rowid,read_at)
         SELECT chat_id,through_rowid,?2 FROM app_agent_session_imports WHERE chat_id=?1
         ON CONFLICT(chat_id) DO UPDATE SET read_rowid=excluded.read_rowid,read_at=excluded.read_at",
        params![input.chat_id,clock.now_iso()],
    ).map_err(AppStorageError::sqlite)?;
    let event = sessions::branch_session_created_event(&tx, &input.chat_id, clock)?;
    tx.commit().map_err(AppStorageError::sqlite)?;
    events::publish(subscribers, &event);
    Ok(true)
}

pub(super) fn mark_pending(
    db: &Connection,
    chat_id: &str,
) -> Result<Option<bool>, AppStorageError> {
    db.execute(
        "UPDATE app_agent_session_imports SET state='pending' WHERE chat_id=?1 AND state='ready'
         AND NOT EXISTS(SELECT 1 FROM turns WHERE chat_id=?1)
         AND NOT EXISTS(SELECT 1 FROM session_queued_messages WHERE chat_id=?1)
         AND NOT EXISTS(SELECT 1 FROM app_automations WHERE target_session_id=?1 AND state<>'deleted')
         AND NOT EXISTS(SELECT 1 FROM app_session_relocations WHERE session_id=?1
             AND phase IN ('preparing','prepared','bound'))",
        [chat_id],
    ).map_err(AppStorageError::sqlite)?;
    db.query_row(
        "SELECT state='pending' FROM app_agent_session_imports WHERE chat_id=?1",
        [chat_id],
        |row| row.get(0),
    )
    .optional()
    .map_err(AppStorageError::sqlite)
}

pub(super) fn erase_batch(db: &Connection, chat_id: &str) -> Result<usize, AppStorageError> {
    // Each imported turn has at most two adjacent message rows. The first 32
    // rows cover up to 16 whole turns even when one side has no message.
    db.execute(
        "WITH head AS (
            SELECT rowid,turn_id,octet_length(text) AS bytes
            FROM messages INDEXED BY messages_chat_rowid_idx
            WHERE chat_id=?1 ORDER BY rowid LIMIT 32
         ), turn_sizes AS (
            SELECT min(rowid) AS first,max(rowid) AS last,sum(bytes) AS bytes
            FROM head GROUP BY turn_id,CASE WHEN turn_id IS NULL THEN rowid END
            ORDER BY first LIMIT 16
         ), batch AS (
            SELECT last,sum(bytes) OVER (ORDER BY first) AS total,
                   row_number() OVER (ORDER BY first) AS number FROM turn_sizes
         )
         DELETE FROM messages WHERE chat_id=?1 AND rowid<=(
            SELECT max(last) FROM batch WHERE number=1 OR total<=65536
         )",
        [chat_id],
    )
    .map_err(AppStorageError::sqlite)
}

pub(super) fn close_interrupted_runs(db: &Connection, now: &str) -> Result<(), AppStorageError> {
    let mut stmt = db
        .prepare(
            "SELECT r.agent,r.result_json,(SELECT count(*) FROM app_agent_session_imports i
           WHERE i.agent=r.agent AND i.run_id=r.run_id AND i.state='ready')
         FROM app_agent_import_runs r WHERE r.finished_at IS NULL",
        )
        .map_err(AppStorageError::sqlite)?;
    let open = stmt
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, Option<String>>(1)?,
                row.get::<_, usize>(2)?,
            ))
        })
        .map_err(AppStorageError::sqlite)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(AppStorageError::sqlite)?;
    for (agent, json, imported) in open {
        let result = json
            .as_deref()
            .map(serde_json::from_str)
            .transpose()
            .map_err(sessions::json_error)?;
        let mut counts = match result {
            Some(SessionImportResult::Import(counts)) => counts,
            _ => super::ImportResult::default(),
        };
        counts.imported = imported;
        counts.stopped = true;
        let json = serde_json::to_string(&SessionImportResult::Import(counts))
            .map_err(sessions::json_error)?;
        db.execute(
            "UPDATE app_agent_import_runs SET finished_at=?2,result_json=?3 WHERE agent=?1",
            params![agent, now, json],
        )
        .map_err(AppStorageError::sqlite)?;
    }
    Ok(())
}
