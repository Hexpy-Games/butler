use super::super::{
    AppApplication, AppChatKind, AppCreateSessionInput, AppCreateSessionRequest, AppStorageError,
    GatewayApplicationError, app_error,
};
use super::{outbox, proposal_panel};
use crate::gateway::{
    AppWorkspaceMode, GatewayApplication, InputOrigin, MessageSendRequest, SendMessageCommand,
};
use rusqlite::{OptionalExtension, params};
use serde_json::{Value, json};

impl AppApplication {
    pub(super) async fn route_proposal(
        &self,
        bundle: &str,
        pattern: &str,
        candidate: &Value,
        run: bool,
    ) -> Result<Option<Value>, GatewayApplicationError> {
        let panel = self.panel_candidate(bundle, pattern).await?;
        let step = panel["action"]["prompt"]
            .as_str()
            .filter(|_| run)
            .unwrap_or_default()
            .trim()
            .to_owned();
        let fields = proposal_panel::fields(candidate);
        if fields.route["to"] == "here" {
            let outside = fields.kind == "research";
            let origin = (bundle, pattern, &candidate["action"]["title"], outside);
            self.enqueue_start("general".into(), origin, None, step)
                .await?;
            return Ok(None);
        }
        self.start_conversation(bundle, pattern, candidate, &panel, step)
            .await
            .map(Some)
    }

    async fn panel_candidate(
        &self,
        bundle: &str,
        pattern: &str,
    ) -> Result<Value, GatewayApplicationError> {
        let source = format!("pattern-bundle:{bundle}");
        let pattern_id = pattern.to_owned();
        self.storage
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
            .map_err(app_error)
    }

    pub(super) async fn start_conversation(
        &self,
        bundle: &str,
        pattern: &str,
        candidate: &Value,
        panel_candidate: &Value,
        step: String,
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
        let body = panel_candidate["body"]
            .as_str()
            .unwrap_or(fields.prompt)
            .to_owned();
        let outside = fields.kind == "research";
        let origin = (bundle, pattern, &candidate["action"]["title"], outside);
        self.enqueue_start(session_id.clone(), origin, Some(body), step)
            .await?;
        Ok(json!({"session_id":session_id,"title":title}))
    }

    /// Butler's first message in the place, then the accepted step as Butler's own turn input, after it.
    async fn enqueue_start(
        &self,
        chat: String,
        (bundle, pattern, title, outside): (&str, &str, &Value, bool),
        body: Option<String>,
        step: String,
    ) -> Result<(), GatewayApplicationError> {
        if body.is_none() && step.is_empty() {
            return Ok(());
        }
        let start = format!("pattern-start:{bundle}:{pattern}");
        let run = format!("pattern-run:{bundle}:{pattern}");
        let clock = &self.dependencies.identity_clock;
        let (start_id, run_id, now) = (clock.new_uuid(), clock.new_uuid(), clock.now_iso());
        let title = title.clone();
        self.storage.execute(move |db| {
            let tx = db.savepoint().map_err(AppStorageError::sqlite)?;
            if let Some(body) = &body {
                outbox::enqueue(&tx, (&start_id, &chat), &start, "pattern_start", body, &json!({"title": title}), &now)?;
            }
            if !step.is_empty() {
                // Accepting is the user's input: it ends the Stop this chat waits behind.
                super::super::queue::resume(&tx, &chat)?;
                let after = body.as_ref().map(|_| start.as_str());
                outbox::enqueue(&tx, (&run_id, &chat), &run, "pattern_run", &step, &json!({"after": after, "title": title, "outside": outside}), &now)?;
                tx.execute("UPDATE app_initiated_messages SET message_id=?1,bypass_quiet_hours=1 WHERE id=?2 AND message_id IS NULL",
                    params![super::super::admission_identity::canonical_client_id(&run_id), run_id]).map_err(AppStorageError::sqlite)?;
            }
            tx.commit().map_err(AppStorageError::sqlite)
        }).await.map_err(app_error)?;
        self.automation_wake.notify_one();
        Ok(())
    }

    /// Runs an accepted step as Butler's own input: its user row is hidden (message_visibility), never shown as typed.
    pub(super) async fn deliver_run(&self, id: String) -> Result<(), GatewayApplicationError> {
        let key = id.clone();
        let row = self
            .storage
            .read(move |db| {
                db.query_row(
                    "SELECT chat_id,text FROM app_initiated_messages WHERE id=?1 AND state='held'",
                    [key],
                    |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
                )
                .optional()
                .map_err(AppStorageError::sqlite)
            })
            .await
            .map_err(app_error)?;
        let Some((chat, text)) = row else {
            return Ok(());
        };
        let Some(_posting) = super::posting::Reservation::claim(self, id.clone())
            .await
            .map_err(app_error)?
        else {
            return Ok(());
        };
        self.send_message(SendMessageCommand {
            origin: InputOrigin::System,
            chat_id: chat,
            request: MessageSendRequest {
                text: Some(json!(text)),
                client_message_id: Some(json!(id)),
                ..Default::default()
            },
        })
        .await?;
        let now = self.dependencies.identity_clock.now_iso();
        self.storage.execute(move |db| {
            db.execute("UPDATE app_initiated_messages SET state='posted',posting=0,posted_at=?2 WHERE id=?1", params![id, now])
                .map_err(AppStorageError::sqlite)?;
            Ok(())
        }).await.map_err(app_error)
    }
}
