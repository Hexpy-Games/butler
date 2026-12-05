//! Gateway-owned schedule creation after the user's proposal decision.
use super::super::{
    AppApplication, AppMemoryCommand, GatewayApplicationError, app_error, events, public,
};
use super::{outbox, proposal_panel, research};
use crate::gateway::GatewayApplication;
use rusqlite::OptionalExtension;
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

struct PanelChange {
    state: String,
    automation_id: Option<String>,
    conversation: Option<Value>,
    language: String,
}

impl AppApplication {
    pub(in crate::gateway::application) async fn collect_proposals(
        &self,
    ) -> Result<(), GatewayApplicationError> {
        let view = self
            .dependencies
            .memory_management
            .execute(
                AppMemoryCommand::PatternProposals,
                self.memory_event_sink(),
                CancellationToken::new(),
            )
            .await?;
        let bundles = view["bundles"].as_array().cloned().unwrap_or_default();
        let clock = self.dependencies.identity_clock.clone();
        let facts = self.dependencies.settings_facts.snapshot()?;
        let enabled =
            facts.native_settings["proactive_settings"]["proactive_research_enabled"] != false;
        self.storage
            .execute(move |db| {
                let language = super::super::settings::ui_language(db, &facts)?;
                for bundle in bundles {
                    let (Some(id), Some(candidates)) =
                        (bundle["id"].as_str(), bundle["candidates"].as_array())
                    else {
                        continue;
                    };
                    if !candidates
                        .iter()
                        .any(|candidate| candidate["state"] == "pending")
                    {
                        continue;
                    }
                    let mut panel = proposal_panel::panel(id, candidates);
                    let source = format!("pattern-bundle:{id}");
                    let identity = (&*clock.new_uuid(), "general");
                    let now = clock.now_iso();
                    if enabled
                        && candidates.iter().any(|candidate| {
                            let fields = proposal_panel::fields(candidate);
                            candidate["state"] == "pending"
                                && fields.kind == "research"
                                && fields.brief.is_some()
                        })
                    {
                        research::stage(db, identity, &source, &json!({"panel":panel}), &now)?;
                        continue;
                    }
                    proposal_panel::drop_empty_research(&mut panel);
                    let text = proposal_panel::compose_text(&panel, language.as_str());
                    if !text.is_empty() {
                        proposal_panel::redact(&mut panel);
                        outbox::enqueue(
                            db,
                            identity,
                            &source,
                            "pattern_proposal",
                            &text,
                            &json!({"panel":panel}),
                            &now,
                        )?;
                    }
                }
                Ok(())
            })
            .await
            .map_err(app_error)?;
        self.resume_research().await?;
        self.automation_wake.notify_one();
        Ok(())
    }

    pub(in crate::gateway::application) async fn decide_proposal(
        &self,
        bundle_id: String,
        pattern_id: String,
        decision: String,
        revision: u64,
        cancellation: CancellationToken,
    ) -> Result<Value, GatewayApplicationError> {
        let _decision = self.initiated_decisions.lock().await;
        let port = &self.dependencies.memory_management;
        let view = port
            .execute(
                AppMemoryCommand::PatternProposals,
                self.memory_event_sink(),
                cancellation.clone(),
            )
            .await?;
        let candidate = candidate(self, &view, &bundle_id, &pattern_id, revision).await?;
        let language = self.initiated_gate().await?.language;
        let accepted = decision == "accepted";
        let schedule = candidate["action"]["kind"] == "schedule";
        let automation = if accepted && schedule {
            Some(self.create_proposal_schedule(candidate).await?)
        } else {
            None
        };
        let mut response = match port
            .execute(
                AppMemoryCommand::DecidePattern {
                    bundle_id: bundle_id.clone(),
                    pattern_id: pattern_id.clone(),
                    decision: decision.clone(),
                    expected_revision: revision,
                },
                self.memory_event_sink(),
                cancellation,
            )
            .await
        {
            Ok(response) => response,
            Err(error) => {
                if let Some(id) = automation {
                    self.delete_automation_owned(id).await?;
                }
                return Err(error);
            }
        };
        let conversation = if accepted {
            self.route_proposal(&bundle_id, &pattern_id, candidate)
                .await?
        } else {
            None
        };
        if let Some(conversation) = &conversation {
            response["conversation"] = conversation.clone();
        }
        let here = accepted && !schedule && conversation.is_none();
        if let Some(id) = &automation {
            response["automation_id"] = json!(id);
        }
        let change = PanelChange {
            state: decision,
            automation_id: automation,
            conversation,
            language,
        };
        self.update_proposal_panel(bundle_id.clone(), pattern_id.clone(), change)
            .await?;
        if here {
            let turn = self
                .run_suggestion(&bundle_id, &pattern_id, candidate)
                .await?;
            response["turn_id"] = json!(turn);
        }
        Ok(response)
    }

    /// Agreed one-time work runs at once in 대화, sent as the user's request like a home card.
    async fn run_suggestion(
        &self,
        bundle: &str,
        key: &str,
        candidate: &Value,
    ) -> Result<Option<String>, GatewayApplicationError> {
        let prompt = candidate["action"]["prompt"]
            .as_str()
            .filter(|p| !p.trim().is_empty())
            .or_else(|| candidate["message"].as_str())
            .unwrap_or_default();
        let sent = self
            .send_message(crate::gateway::SendMessageCommand {
                chat_id: "general".into(),
                request: crate::gateway::MessageSendRequest {
                    text: Some(json!(prompt)),
                    client_message_id: Some(json!(format!("suggestion-{bundle}-{key}"))),
                    ..Default::default()
                },
            })
            .await?;
        Ok(sent.turn.map(|turn| turn.id))
    }

    async fn create_proposal_schedule(
        &self,
        candidate: &Value,
    ) -> Result<String, GatewayApplicationError> {
        let action = &candidate["action"];
        let weekdays = action["schedule"]["type"] == "weekdays";
        let gate = self.initiated_gate().await?;
        let input = serde_json::from_value(json!({"title":action["title"], "prompt_body":action["prompt"],
            "target_session_id":"general", "schedule":{"kind":if weekdays {"weekly"} else {"daily"},
            "time":action["schedule"]["time"], "weekdays":if weekdays {vec![1,2,3,4,5]} else {vec![]}, "tz":gate.tz}}))
            .map_err(GatewayApplicationError::internal_from)?;
        let result = self.create_automation_owned(input).await?;
        result.automation["id"]
            .as_str()
            .map(str::to_owned)
            .ok_or_else(GatewayApplicationError::internal)
    }

    async fn update_proposal_panel(
        &self,
        bundle: String,
        pattern: String,
        change: PanelChange,
    ) -> Result<(), GatewayApplicationError> {
        let now = self.dependencies.identity_clock.now_iso();
        let subscribers = self.subscribers.clone();
        self.storage
            .execute(move |db| {
                let tx = db
                    .savepoint()
                    .map_err(super::super::AppStorageError::sqlite)?;
                let source = format!("pattern-bundle:{bundle}");
                let stored: Option<String> = tx
                    .query_row(
                        "SELECT payload_json FROM app_initiated_messages WHERE source_key=?1",
                        [&source],
                        |r| r.get(0),
                    )
                    .optional()
                    .map_err(super::super::AppStorageError::sqlite)?;
                if let Some(stored) = stored {
                    let mut payload: Value =
                        serde_json::from_str(&stored).map_err(outbox::json_error)?;
                    if let Some(candidates) = payload["panel"]["candidates"].as_array_mut() {
                        for candidate in
                            candidates.iter_mut().filter(|c| c["pattern_id"] == pattern)
                        {
                            candidate["state"] = json!(change.state);
                            if let Some(id) = &change.automation_id {
                                candidate["automation_id"] = json!(id);
                            }
                            if let Some(conversation) = &change.conversation {
                                candidate["conversation"] = conversation.clone();
                            }
                        }
                    }
                    let text = proposal_panel::compose_text(&payload["panel"], &change.language);
                    let event = outbox::update_payload_with_text(
                        &tx,
                        &source,
                        &payload,
                        (!text.is_empty()).then_some(text.as_str()),
                        &now,
                    )?;
                    tx.commit().map_err(super::super::AppStorageError::sqlite)?;
                    if let Some(event) = event {
                        events::publish(&subscribers, &event);
                    }
                }
                Ok(())
            })
            .await
            .map_err(app_error)
    }
}

async fn candidate<'a>(
    app: &AppApplication,
    view: &'a Value,
    bundle: &str,
    pattern: &str,
    revision: u64,
) -> Result<&'a Value, GatewayApplicationError> {
    let candidate = view["bundles"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|b| b["id"] == bundle)
        .and_then(|b| b["candidates"].as_array())
        .into_iter()
        .flatten()
        .find(|c| c["pattern_id"] == pattern)
        .ok_or_else(|| public(404, "pattern_not_found", "Pattern not found."))?;
    let source = format!("pattern-bundle:{bundle}");
    let posted: bool = app
        .storage
        .execute(move |db| {
            db.query_row(
                "SELECT EXISTS(SELECT 1 FROM app_initiated_messages WHERE source_key=?1 AND state='posted')",
                [&source],
                |row| row.get(0),
            )
            .map_err(super::super::AppStorageError::sqlite)
        })
        .await
        .map_err(app_error)?;
    if !posted || view["revision"].as_u64() != Some(revision) || candidate["state"] != "pending" {
        return Err(public(
            409,
            "pattern_conflict",
            "This suggestion was already handled.",
        ));
    }
    Ok(candidate)
}
pub(in crate::gateway::application) fn public_proposals(view: &mut Value) {
    if let Some(bundles) = view["bundles"].as_array_mut() {
        for bundle in bundles {
            proposal_panel::redact(bundle);
        }
    }
}
