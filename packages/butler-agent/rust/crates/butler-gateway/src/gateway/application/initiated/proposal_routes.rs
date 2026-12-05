use super::super::{
    AppApplication, AppChatKind, AppCreateSessionInput, AppCreateSessionRequest, AppStorageError,
    GatewayApplicationError, app_error,
};
use super::{outbox, proposal_panel};
use crate::gateway::AppWorkspaceMode;
use rusqlite::OptionalExtension;
use serde_json::{Value, json};

impl AppApplication {
    pub(super) async fn route_proposal(
        &self,
        bundle: &str,
        pattern: &str,
        candidate: &Value,
    ) -> Result<Option<Value>, GatewayApplicationError> {
        if proposal_panel::fields(candidate).route["to"] == "here" {
            return Ok(None);
        }
        let source = format!("pattern-bundle:{bundle}");
        let pattern_id = pattern.to_owned();
        let panel = self.storage
            .read(move |db| {
                let candidate: Option<String> = db.query_row(
                    "SELECT candidate.value FROM app_initiated_messages, json_each(payload_json, '$.panel.candidates') AS candidate
                     WHERE source_key=?1 AND json_extract(candidate.value, '$.pattern_id')=?2",
                    [&source, &pattern_id],
                    |row| row.get(0),
                ).optional().map_err(AppStorageError::sqlite)?;
                candidate.map_or(Ok(Value::Null), |candidate| {
                    serde_json::from_str(&candidate).map_err(outbox::json_error)
                })
            })
            .await
            .map_err(app_error)?;
        self.start_conversation(bundle, pattern, candidate, &panel)
            .await
            .map(Some)
    }

    pub(super) async fn start_conversation(
        &self,
        bundle: &str,
        pattern: &str,
        candidate: &Value,
        panel_candidate: &Value,
    ) -> Result<Value, GatewayApplicationError> {
        let fields = proposal_panel::fields(candidate);
        let route = fields.route["to"].as_str().unwrap_or("here");
        let id = fields.route["id"].as_str();
        let hint = format!("proposal-{bundle}-{pattern}").to_ascii_lowercase();
        let target = if route == "chat" { id } else { None }.map(str::to_owned);
        let existing = self.storage.read({
            let hint = hint.clone();
            move |db| db.query_row(
                "SELECT id,title FROM chats WHERE id=?1 AND archived=0 OR id=?2 ORDER BY id=?1 DESC LIMIT 1",
                rusqlite::params![target, hint],
                |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
            ).optional().map_err(AppStorageError::sqlite)
        }).await.map_err(app_error)?;
        let (session_id, title) = if let Some(existing) = existing {
            existing
        } else {
            let session = self
                .create_session_owned(
                    AppCreateSessionRequest {
                        input: AppCreateSessionInput {
                            kind: if route == "project" {
                                AppChatKind::Project
                            } else {
                                AppChatKind::Chat
                            },
                            title: fields.topic.map(str::to_owned),
                            project_id: id.filter(|_| route == "project").map(str::to_owned),
                            group_id: id.filter(|_| route == "new_chat").map(str::to_owned),
                            session_hint: Some(hint),
                        },
                        workspace_mode: AppWorkspaceMode::Local,
                        computer_id: None,
                    },
                    self.dependencies.service_shutdown.clone(),
                )
                .await?
                .session;
            (session.id, session.title)
        };
        let source = format!("pattern-start:{bundle}:{pattern}");
        let body = panel_candidate["body"]
            .as_str()
            .unwrap_or(fields.prompt)
            .to_owned();
        let clock = &self.dependencies.identity_clock;
        let id = clock.new_uuid();
        let now = clock.now_iso();
        let target = session_id.clone();
        self.storage
            .execute(move |db| {
                let tx = db.savepoint().map_err(AppStorageError::sqlite)?;
                outbox::enqueue(
                    &tx,
                    (&id, &target),
                    &source,
                    "pattern_start",
                    &body,
                    &json!({}),
                    &now,
                )?;
                tx.commit().map_err(AppStorageError::sqlite)
            })
            .await
            .map_err(app_error)?;
        self.automation_wake.notify_one();
        Ok(json!({"session_id":session_id,"title":title}))
    }
}
