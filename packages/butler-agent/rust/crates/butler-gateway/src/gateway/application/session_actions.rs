//! What the conversation tool asks of the App beyond the sidebar's own actions.

use rusqlite::{Connection, OptionalExtension};
use serde_json::{Value, json};

use super::{
    AppApplication, AppRelocateSessionRequest, AppStorageError, GatewayApplicationError, app_error,
    queue_dispatcher, sessions::identity::resolve_owner, space,
};

impl AppApplication {
    pub(crate) async fn resolve_session_actions_owned(
        &self,
        ids: Vec<String>,
        project_id: Option<String>,
    ) -> Result<Value, GatewayApplicationError> {
        let project_name = match project_id {
            Some(id) => Some(self.open_project_name(id).await?),
            None => None,
        };
        let mut chats = Vec::new();
        let mut unknown = Vec::new();
        for id in ids {
            match self.action_chat(id.clone()).await? {
                Some((session_id, title, previous)) => {
                    let runtime_session_id = self.runtime_hint(&session_id).await?;
                    let mut chat = json!({"session_id":session_id,"title":title,
                        "runtime_session_id":runtime_session_id});
                    if let Some(previous) = previous {
                        chat["previous_title"] = previous.into();
                    }
                    chats.push(chat);
                }
                None => unknown.push(id),
            }
        }
        Ok(json!({"chats":chats,"unknown":unknown,"project_name":project_name}))
    }

    /// The App chat behind `id`: its id, title, and the title the tool
    /// replaced; `None` when the App has no such chat.
    async fn action_chat(
        &self,
        id: String,
    ) -> Result<Option<(String, String, Option<String>)>, GatewayApplicationError> {
        let session = match self.resolve_source_session_id(id.clone()).await {
            Ok(session) => Some(session),
            Err(GatewayApplicationError::Public { status: 404, .. }) => None,
            Err(error) => return Err(error),
        };
        self.storage
            .read(move |db| {
                let session = match session {
                    Some(session) => Some(session),
                    None => known_chat(db, &id)?,
                };
                let Some(session) = session else {
                    return Ok(None);
                };
                Ok(chat_titles(db, &session)?.map(|(title, previous)| (session, title, previous)))
            })
            .await
            .map_err(app_error)
    }

    async fn open_project_name(&self, id: String) -> Result<String, GatewayApplicationError> {
        self.storage
            .read(move |db| {
                db.query_row(
                    "SELECT display_name FROM projects WHERE id=?1 AND archived=0",
                    [id],
                    |row| row.get(0),
                )
                .optional()
                .map_err(AppStorageError::sqlite)
            })
            .await
            .map_err(app_error)?
            .ok_or_else(|| {
                public(
                    404,
                    "project_unavailable",
                    "사용 가능한 프로젝트를 선택해 주세요.",
                )
            })
    }

    /// The shared stop only logs failures, so the turn is stopped here first to report one.
    pub(crate) async fn stop_session_owned(
        &self,
        id: String,
    ) -> Result<(), GatewayApplicationError> {
        let chat = id.clone();
        let computer = self
            .storage
            .read(move |db| chat_computer(db, &chat))
            .await
            .map_err(app_error)?
            .ok_or_else(|| public(404, "session_not_found", "Session not found."))?;
        if computer.is_some() {
            return Err(public(
                409,
                "remote_session_unsupported",
                "This conversation runs on another computer.",
            ));
        }
        let chat = id.clone();
        let turn = self
            .storage
            .read(move |db| queue_dispatcher::active_turn(db, &chat))
            .await
            .map_err(app_error)?;
        let outcome = match turn {
            Some(turn) => match self.cancel_turn_owned(turn).await {
                // That turn is already finishing.
                Err(GatewayApplicationError::Public { code, .. })
                    if code == "turn_not_cancellable" =>
                {
                    Ok(())
                }
                result => result.map(drop),
            },
            None => Ok(()),
        };
        self.stop_session_work(&id, true).await;
        outcome
    }

    pub(crate) async fn move_session_owned(
        &self,
        operation_id: String,
        id: String,
        project_id: Option<String>,
    ) -> Result<(), GatewayApplicationError> {
        let expected_revision = self
            .storage
            .execute(|db| space::read_view(db))
            .await
            .map_err(app_error)?
            .revision;
        let request = AppRelocateSessionRequest {
            operation_id,
            session_id: id,
            expected_revision,
            target_key: project_id.map(|project| format!("p:{project}")),
            position: space::AppSpacePosition::Inside,
        };
        match self.relocate_session_owned(request).await {
            Ok(_) => Ok(()),
            // Already where it was asked to go.
            Err(GatewayApplicationError::Public { code, .. }) if code == "same_session_context" => {
                Ok(())
            }
            Err(error) => Err(error),
        }
    }
}

/// A chat named by its conversation id, or by the runtime id that owns it.
fn known_chat(db: &Connection, id: &str) -> Result<Option<String>, AppStorageError> {
    let conversation = db
        .query_row(
            "SELECT id FROM chats WHERE conversation_session_id=?1",
            [id],
            |row| row.get(0),
        )
        .optional()
        .map_err(AppStorageError::sqlite)?;
    match conversation {
        Some(chat) => Ok(Some(chat)),
        None => resolve_owner(db, id),
    }
}

/// The chat's title and, when the tool changed it, the one it had before.
fn chat_titles(
    db: &Connection,
    id: &str,
) -> Result<Option<(String, Option<String>)>, AppStorageError> {
    db.query_row(
        "SELECT title,NULLIF(title_before_tool,title) FROM chats WHERE id=?1",
        [id],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )
    .optional()
    .map_err(AppStorageError::sqlite)
}

/// The computer the chat runs on; the outer `None` is a chat the App lacks.
fn chat_computer(db: &Connection, id: &str) -> Result<Option<Option<String>>, AppStorageError> {
    db.query_row("SELECT computer_id FROM chats WHERE id=?1", [id], |row| {
        row.get(0)
    })
    .optional()
    .map_err(AppStorageError::sqlite)
}

fn public(status: u16, code: &str, message: &str) -> GatewayApplicationError {
    GatewayApplicationError::Public {
        status,
        code: code.to_owned(),
        message: message.to_owned(),
        source: None,
    }
}
