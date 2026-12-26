//! Whose text a deletion may remove: a living chat with the same id or session
//! keeps its own.
use std::collections::BTreeSet;

use butler_turn::conversation::{ConversationCode, ConversationError};

use super::{super::identity, Failure, live::stop_live_turns};
use crate::gateway::{
    GatewayApplicationError,
    application::{AppApplication, app_error, storage::AppStorageError},
};

/// Refuses to purge anything while a living chat has this id or owns a session.
pub(super) async fn ensure_unowned(
    app: &AppApplication,
    id: String,
    sessions: BTreeSet<String>,
) -> Result<(), Failure> {
    let owned = owned(app, id, sessions)
        .await
        .map_err(|error| ("ownership", error))?;
    if owned {
        return Err((
            "ownership",
            GatewayApplicationError::public(409, "purge_identity_owned", "Still owned."),
        ));
    }
    Ok(())
}

/// Stops what a deleted chat and its workers still run and hides their text
/// from readers, ahead of the purge and under the purge's own ownership check.
pub(in super::super) async fn hide_deleted(
    app: &AppApplication,
    id: String,
    hint: String,
) -> Result<(), GatewayApplicationError> {
    let sessions = owned_tree(app, id.clone(), hint)
        .await
        .map_err(|(_, error)| error)?;
    // A turn that could not be stopped must not keep the text readable.
    let stopped = stop_live_turns(app, &id, sessions.clone()).await;
    let hidden = app.dependencies.conversation_purge.hide(sessions).await;
    stopped.and(hidden)
}

/// The chat's runtime session and its workers, unless a living chat owns any.
async fn owned_tree(
    app: &AppApplication,
    id: String,
    hint: String,
) -> Result<BTreeSet<String>, Failure> {
    let sessions = app
        .dependencies
        .conversation_purge
        .tree(hint)
        .await
        .map_err(|error| ("tree", error))?;
    ensure_unowned(app, id, sessions.clone()).await?;
    Ok(sessions)
}

/// Whether a living chat has this id or owns one of the sessions.
pub(in super::super) async fn owned(
    app: &AppApplication,
    id: String,
    sessions: BTreeSet<String>,
) -> Result<bool, GatewayApplicationError> {
    app.storage
        .read(move |db| {
            let exists: bool = db
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM chats WHERE id=?1)",
                    [id],
                    |row| row.get(0),
                )
                .map_err(AppStorageError::sqlite)?;
            if exists {
                return Ok(true);
            }
            for session in &sessions {
                if identity::resolve_owner(db, session)?.is_some() {
                    return Ok(true);
                }
            }
            Ok(false)
        })
        .await
        .map_err(app_error)
}

/// Whether a purge was refused because the text is a living chat's: there is
/// then nothing of the deleted chat left to hold back.
pub(super) fn owned_by_living_chat(error: &GatewayApplicationError) -> bool {
    match error {
        GatewayApplicationError::Public { code, .. } => code == "purge_identity_owned",
        GatewayApplicationError::Internal { source } => source
            .as_deref()
            .and_then(|source| source.downcast_ref::<ConversationError>())
            .is_some_and(|source| {
                source.code() == ConversationCode::ConversationPurgeOwnedElsewhere.as_str()
            }),
    }
}
