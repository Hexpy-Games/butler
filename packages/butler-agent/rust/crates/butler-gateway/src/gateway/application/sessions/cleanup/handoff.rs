//! What a deletion does before it answers.
use super::super::purge::hide_deleted;
use super::{AppApplication, AppStorageError, GatewayApplicationError, app_error, canon_queue};
use super::{close_deleted, deletion_pending, log_left};
use rusqlite::OptionalExtension;

impl AppApplication {
    /// The deletion of `chats` was committed: stops the model work that would
    /// still send their text.
    pub(in crate::gateway::application) fn deletion_accepted(&self, chats: &[String]) {
        self.dependencies.conversation_purge.deletion_accepted();
        for chat in chats {
            self.session_titles.cancel(chat);
            self.smart_groups.cancel(chat);
        }
    }
}

/// A project delete answers without waiting for any purge: each chat's standing
/// permissions end here, and the worker closes its owners and finishes its
/// cleanup.
pub(in crate::gateway::application) async fn hand_to_purge(
    app: &AppApplication,
    sessions: Vec<String>,
) {
    if !sessions.is_empty() {
        app.deletion_accepted(&sessions);
    }
    for session in sessions {
        // Canon keeps its own receipt. A failure does not skip a later chat.
        if let Err(error) =
            canon_queue::complete_delete(app, format!("session-delete:{session}")).await
        {
            log_left(&session, &error);
        }
        if let Err(error) = close_receipt(app, session.clone()).await {
            log_left(&session, &error);
        }
    }
    app.purge_worker.wake();
}

/// [`close_deleted`] for the hint in the chat's delete receipt.
async fn close_receipt(
    app: &AppApplication,
    session_id: String,
) -> Result<(), GatewayApplicationError> {
    let id = session_id.clone();
    let hint = app
        .storage
        .read(move |db| {
            db.query_row(
                "SELECT session_hint FROM app_session_delete_cleanups WHERE session_id=?1",
                [session_id],
                |row| row.get::<_, Option<String>>(0),
            )
            .optional()
            .map_err(AppStorageError::sqlite)
        })
        .await
        .map_err(app_error)?;
    let Some(hint) = hint.flatten() else {
        return Ok(());
    };
    // A chat created again under the old id keeps what it holds.
    if !deletion_pending(app, hint.clone()).await? {
        return Ok(());
    }
    // Every step runs; recall and continuity must not wait for the purge.
    let hidden = hide_deleted(app, id, hint.clone()).await;
    let approvals = close_deleted(app, hint.clone()).await;
    let context = app
        .dependencies
        .authority_handoff
        .delete_session_context(hint)
        .await;
    hidden.and(approvals).and(context)
}
