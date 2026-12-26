//! What a deleted chat still runs keeps every store from being purged: a turn
//! cut by a crash stays live for a retry that no one can ask for any more.
use std::collections::BTreeSet;

use super::super::super::AppCancellation;
use crate::gateway::{GatewayApplicationError, application::AppApplication};

/// Durably stops the live turns of a deleted chat's sessions, which the caller
/// has checked to be no living chat's. Repeating is safe; the purge goes on once
/// the stops took effect.
pub(super) async fn stop_live_turns(
    app: &AppApplication,
    id: &str,
    sessions: BTreeSet<String>,
) -> Result<(), GatewayApplicationError> {
    let live = app
        .dependencies
        .conversation_purge
        .live_turns(sessions)
        .await?;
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
            .await?;
    }
    Ok(())
}
