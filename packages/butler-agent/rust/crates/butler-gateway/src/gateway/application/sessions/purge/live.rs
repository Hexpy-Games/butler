//! What a deleted chat still runs keeps every store from being purged: a turn
//! cut by a crash stays live for a retry that no one can ask for any more.
use super::{super::super::AppCancellation, Failure, ownership::owned_tree};
use crate::gateway::application::AppApplication;

/// Durably stops the live turns of the deleted chat and its workers. Repeating
/// is safe; the purge goes on once the stops took effect.
pub(super) async fn stop_live_turns(
    app: &AppApplication,
    id: &str,
    hint: &str,
) -> Result<(), Failure> {
    let sessions = owned_tree(app, id.to_owned(), hint.to_owned()).await?;
    let live = app
        .dependencies
        .conversation_purge
        .live_turns(sessions)
        .await
        .map_err(|error| ("live_turns", error))?;
    for (session_id, turn_id) in live {
        app.dependencies
            .native_ingress
            .enqueue_cancel(AppCancellation {
                chat_id: id.to_owned(),
                session_id,
                request_id: format!("cancel:{turn_id}"),
                turn_id,
                requested_at: app.dependencies.identity_clock.now_iso(),
                app_queue_claim_id: None,
            })
            .await
            .map_err(|error| ("stop", error))?;
    }
    Ok(())
}
