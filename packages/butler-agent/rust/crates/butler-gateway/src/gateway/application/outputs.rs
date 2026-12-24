//! Output projections share the existing artifact/message ingress on every client.
use super::sessions::identity::{owner_chat_fallback, runtime_hint};
use super::{AppApplication, AppStorageError, GatewayApplicationError, app_error, read_model};
use crate::gateway::{
    ArtifactKind, ArtifactOpenAction, MessageRecord, SessionArtifactSummary, app_session_hint,
};
use butler_runtime::outputs::{OutputStore, OutputSummary};
use rusqlite::{Connection, OptionalExtension};

/// The archive of the first General clear: what is stored as "general" is its own.
fn first_archive(db: &Connection) -> Result<Option<String>, AppStorageError> {
    db.query_row(
        "SELECT archive_id FROM app_output_transfers ORDER BY rowid LIMIT 1",
        [],
        |row| row.get(0),
    )
    .optional()
    .map_err(AppStorageError::sqlite)
}

/// The name new outputs of `chat` are stored under.
pub(super) fn output_store(db: &Connection, chat: &str) -> Result<String, AppStorageError> {
    if chat == "general" && first_archive(db)?.is_some() {
        return Ok(owner_chat_fallback(&runtime_hint(db, chat)?).to_owned());
    }
    Ok(chat.to_owned())
}

/// Every name whose outputs belong to `chat`. Outputs are never moved: a clear
/// changes who owns "general". Late work of the old conversation keeps its name,
/// so it lands in its archive. The transfer row stays even after that archive is
/// deleted, or General would go back to the old name.
pub(super) fn output_stores(
    db: &Connection,
    chat: &str,
    hint: &str,
) -> Result<Vec<String>, AppStorageError> {
    if chat == "general" {
        return Ok(vec![output_store(db, chat)?]);
    }
    let mut stores = vec![chat.to_owned()];
    let own = owner_chat_fallback(hint);
    // Only a rotated hint: the normalised name of "Foo" is chat "foo"'s.
    if hint != app_session_hint(chat) && own != chat && own != "general" {
        stores.push(own.to_owned());
    }
    if first_archive(db)?.as_deref() == Some(chat) {
        stores.push("general".to_owned());
    }
    Ok(stores)
}

/// The outputs of every store of `chat`, reported as the chat's own.
pub(super) fn read_outputs(
    store: &OutputStore,
    chat: &str,
    stores: &[String],
    turns: Option<&[String]>,
) -> std::io::Result<Vec<OutputSummary>> {
    let mut outputs = Vec::new();
    for name in stores {
        outputs.extend(match turns {
            Some(turns) => store.message_summaries(name, turns)?,
            None => store.summaries(name)?,
        });
    }
    for output in &mut outputs {
        if stores.contains(&output.session_id) {
            chat.clone_into(&mut output.session_id);
        }
    }
    Ok(outputs)
}

impl AppApplication {
    pub(super) async fn browser_download_context_owned(
        &self,
        session_id: String,
    ) -> Result<serde_json::Value, GatewayApplicationError> {
        let session = self.get_session(session_id).await?;
        if session.archived {
            return Err(GatewayApplicationError::internal());
        }
        let project_workspace_path = self.project_workspace_path(session.project_id).await?;
        let workspace = self
            .dependencies
            .session_workspaces
            .download_workspace(super::AppSessionBranchQuery {
                runtime_session_id: session.session_hint,
                project_workspace_path,
            })
            .await?
            .unwrap_or_else(|| self.butler_data.to_string_lossy().into_owned());
        Ok(serde_json::json!({"workspace_path":workspace}))
    }
    pub(super) async fn message_page(
        &self,
        chat_id: String,
        cursor: f64,
        limit: usize,
    ) -> Result<crate::gateway::MessageListView, GatewayApplicationError> {
        let session = chat_id.clone();
        let mut page = self
            .storage
            .read(move |db| read_model::list_messages(db, &chat_id, cursor, limit))
            .await
            .map_err(app_error)?;
        let outputs = self
            .output_message_artifacts(session, &page.messages)
            .await?;
        decorate(&mut page.messages, &outputs);
        Ok(page)
    }
    pub(super) async fn artifact_page(
        &self,
        session_id: String,
    ) -> Result<Vec<crate::gateway::SessionArtifactSummary>, GatewayApplicationError> {
        let outputs = self.output_artifacts(session_id.clone()).await?;
        let mut artifacts = self
            .storage
            .read(move |db| read_model::list_artifacts(db, &session_id))
            .await
            .map_err(app_error)?;
        artifacts.extend(outputs);
        Ok(artifacts)
    }

    pub(super) async fn output_artifacts(
        &self,
        session: String,
    ) -> Result<Vec<SessionArtifactSummary>, GatewayApplicationError> {
        self.output_projection(session, None).await
    }
    pub(super) async fn output_message_artifacts(
        &self,
        session: String,
        messages: &[MessageRecord],
    ) -> Result<Vec<SessionArtifactSummary>, GatewayApplicationError> {
        let turns = messages.iter().filter_map(|m| m.turn_id.clone()).collect();
        self.output_projection(session, Some(turns)).await
    }
    async fn output_projection(
        &self,
        session: String,
        turns: Option<Vec<String>>,
    ) -> Result<Vec<SessionArtifactSummary>, GatewayApplicationError> {
        let store = OutputStore::new(&self.butler_data);
        let chat = session.clone();
        let stores = self
            .storage
            .read(move |db| output_stores(db, &chat, &runtime_hint(db, &chat)?))
            .await
            .map_err(app_error)?;
        tokio::task::spawn_blocking(move || {
            read_outputs(&store, &session, &stores, turns.as_deref()).map(|outputs| {
                outputs
                    .into_iter()
                    .map(|o| SessionArtifactSummary {
                        library_id: None,
                        sha256: None,
                        id: o.output_id.clone(),
                        source_label: None,
                        deliverable: true,
                        session_id: Some(o.session_id),
                        project_id: None,
                        message_id: Some(o.message_id),
                        turn_id: Some(o.turn_id),
                        file_id: None,
                        kind: ArtifactKind::Web,
                        title: o.title,
                        safe_path_label: None,
                        url: Some(format!("/outputs/{}/view", o.output_id)),
                        size_bytes: Some(o.size_bytes),
                        created_at: o.created_at,
                        open_action: Some(ArtifactOpenAction::Route),
                    })
                    .collect()
            })
        })
        .await
        .map_err(GatewayApplicationError::internal_from)?
        .map_err(GatewayApplicationError::internal_from)
    }
    pub(super) async fn collect_session_outputs(
        &self,
        session: String,
        hint: String,
    ) -> Result<(), GatewayApplicationError> {
        let store = OutputStore::new(&self.butler_data);
        let stores = self
            .storage
            .read(move |db| output_stores(db, &session, &hint))
            .await
            .map_err(app_error)?;
        tokio::task::spawn_blocking(move || {
            stores
                .iter()
                .try_for_each(|name| store.remove_session(name))
        })
        .await
        .map_err(GatewayApplicationError::internal_from)?
        .map_err(GatewayApplicationError::internal_from)
    }
}
pub(super) fn decorate(messages: &mut [MessageRecord], outputs: &[SessionArtifactSummary]) {
    for output in outputs {
        let target = messages.iter_mut().rev().find(|m| {
            matches!(m.role, crate::gateway::MessageRole::Assistant) && m.turn_id == output.turn_id
        });
        if let Some(message) = target {
            message
                .artifacts
                .get_or_insert_with(Vec::new)
                .push(output.clone());
        }
    }
}
