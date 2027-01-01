use serde_json::{Value, json};

use super::classifier::{AdmissionOperation, ConversationAdmissionInput, classify};
use super::{AdmissionMetric, ConversationAdmissionTurn, collect_evidence, stringify_optional};
use crate::conversation::ConversationCode;
use crate::conversation::outside::READ_OUTSIDE_REASON;
use crate::conversation::types::*;
use crate::conversation::{ConversationError, ConversationResult};

struct AppendToolInput<'a> {
    kind: ConversationPartKind,
    tool_call_id: String,
    parent_tool_call_id: Option<String>,
    provider_shape: ConversationProviderShape,
    // Passthrough: conversation part content keyed by part kind; tool/provider payloads.
    content_json: Value,
    status: ConversationStatus,
    event_kind: &'a str,
}

impl ConversationAdmissionTurn {
    pub(super) async fn apply(&self, event: ConversationAdmissionInput) -> ConversationResult<()> {
        let decision = classify(&event);
        let _ignored_metric = self
            .input
            .observer
            .admission_metric(AdmissionMetric {
                session_id: self.input.binding.session_id.clone(),
                session_role: self.input.binding.role.clone(),
                source: event.source,
                event_kind: event.kind.clone(),
                admitted: decision.admitted,
                class_name: decision.class_name,
                reason: decision.reason,
            })
            .await;
        let Some(operation) = decision.operation else {
            return Ok(());
        };
        match operation {
            AdmissionOperation::AppendMessage {
                role,
                text,
                visibility,
                source_gateway,
                source_ref,
            } => {
                self.append_message(
                    role,
                    text,
                    visibility,
                    source_gateway,
                    source_ref,
                    &event.kind,
                )
                .await
            }
            AdmissionOperation::AppendTool {
                kind,
                tool_call_id,
                parent_tool_call_id,
                provider_shape,
                content_json,
                status,
            } => {
                self.append_tool(AppendToolInput {
                    kind,
                    tool_call_id,
                    parent_tool_call_id,
                    provider_shape,
                    content_json,
                    status,
                    event_kind: &decision.event_kind,
                })
                .await
            }
        }
    }

    /// A message of its own, so history never reads it as the user's words.
    pub(super) async fn admit_hook_context(&self) -> ConversationResult<()> {
        let Some(text) = self.input.envelope.hook_context.clone() else {
            return Ok(());
        };
        let reference = format!("{}:hook-context", self.input.envelope.event_id);
        let store = &self.input.store;
        if store
            .read_message_by_source_ref(&self.turn.session_id, &reference)
            .await?
            .is_some()
        {
            return Ok(());
        }
        let origin = &self.input.origin;
        store
            .append_hook_context_message(AppendMessageInput {
                session_id: self.turn.session_id.clone(),
                turn_id: Some(self.turn.id.clone()),
                text,
                message_id: None,
                role: ConversationRole::Developer,
                status: None,
                visibility: Some(ConversationVisibility::Model),
                provenance: None,
                source_gateway: Some(self.input.envelope.transport.clone()),
                source_ref: Some(reference),
                origin_kind: Some(ConversationOriginKind::InternalControl),
                origin_ref: origin.reference.clone(),
                origin_reason: Some("hook_context".into()),
                origin_version: Some(origin.version.clone()),
                origin_evidence: Some(origin.evidence.clone()),
                now: None,
                parts: None,
            })
            .await?;
        Ok(())
    }

    async fn append_message(
        &self,
        role: ConversationRole,
        text: String,
        visibility: ConversationVisibility,
        source_gateway: Option<String>,
        source_ref: Option<String>,
        event_kind: &str,
    ) -> ConversationResult<()> {
        if let Some(reference) = source_ref.as_deref()
            && let Some(existing) = self
                .input
                .store
                .read_message_by_source_ref(&self.turn.session_id, reference)
                .await?
        {
            return self.accept_existing(existing, role, &text).await;
        }
        let (origin_kind, origin_reason) = self.message_origin(role);
        let parts = self.message_parts(role, &text).await;
        let input = AppendMessageInput {
            session_id: self.turn.session_id.clone(),
            turn_id: Some(self.turn.id.clone()),
            text,
            message_id: None,
            role,
            status: None,
            visibility: Some(visibility),
            provenance: None,
            source_gateway,
            source_ref,
            origin_kind: Some(origin_kind),
            origin_ref: self.input.origin.reference.clone(),
            origin_reason: Some(origin_reason),
            origin_version: Some(self.input.origin.version.clone()),
            origin_evidence: Some(self.input.origin.evidence.clone()),
            now: None,
            parts,
        };
        let message = if role == ConversationRole::User {
            self.input.store.append_user_message(input).await?
        } else {
            self.input.store.append_assistant_message(input).await?
        };
        let mut state = self.state.lock().await;
        if role == ConversationRole::User && state.request_message_id.is_none() {
            state.request_message_id = Some(message.message.id);
        } else if role == ConversationRole::Assistant
            && (visibility == ConversationVisibility::User || event_kind == "outbound.final")
        {
            state.public_assistant_message_id = Some(message.message.id);
        }
        Ok(())
    }

    async fn message_parts(
        &self,
        role: ConversationRole,
        text: &str,
    ) -> Option<Vec<MessagePartInput>> {
        let mut parts = self.user_parts(role, text);
        if role != ConversationRole::Assistant {
            return parts;
        }
        let state = self.state.lock().await;
        if state.deliverables.is_empty() {
            return parts;
        }
        let entries = parts.get_or_insert_with(|| {
            vec![MessagePartInput {
                kind: ConversationPartKind::Text,
                content_json: json!({"text":text}),
                tool_call_id: None,
                parent_tool_call_id: None,
                provider_shape: None,
                status: None,
            }]
        });
        entries.extend(state.deliverables.values().map(|content| MessagePartInput {
            kind: ConversationPartKind::AttachmentRef,
            content_json: content.clone(),
            tool_call_id: None,
            parent_tool_call_id: None,
            provider_shape: None,
            status: None,
        }));
        parts
    }

    /// The origin recorded on an appended message: assistant messages are
    /// public unless the turn is internal control.
    fn message_origin(&self, role: ConversationRole) -> (ConversationOriginKind, String) {
        let origin = &self.input.origin;
        if role != ConversationRole::Assistant {
            return (origin.kind, origin.reason.clone());
        }
        if origin.reason == READ_OUTSIDE_REASON {
            (ConversationOriginKind::Connector, origin.reason.clone())
        } else if connector_origin(origin) {
            (
                ConversationOriginKind::Connector,
                "derived_connector_content".into(),
            )
        } else if origin.kind == ConversationOriginKind::InternalControl {
            (origin.kind, "verified_internal_control".into())
        } else {
            (
                ConversationOriginKind::AssistantPublic,
                "verified_public_ingress".into(),
            )
        }
    }

    /// A user message with rich content keeps its text and the original
    /// content parts.
    fn user_parts(&self, role: ConversationRole, text: &str) -> Option<Vec<MessagePartInput>> {
        if role != ConversationRole::User {
            return None;
        }
        let content = self.input.envelope.content_parts.clone();
        let answer = self.input.envelope.answer_only.as_deref();
        if content.is_none() && answer.is_none() {
            return None;
        }
        let body = match answer {
            Some(answer) => json!({"text":text,"answer_only":answer}),
            None => json!({"text":text}),
        };
        let part = |kind, content_json| MessagePartInput {
            kind,
            content_json,
            tool_call_id: None,
            parent_tool_call_id: None,
            provider_shape: None,
            status: None,
        };
        let mut parts = vec![part(ConversationPartKind::Text, body)];
        parts.extend(content.map(|content| part(ConversationPartKind::MessageContent, content)));
        Some(parts)
    }

    async fn accept_existing(
        &self,
        message: ConversationMessageWithParts,
        role: ConversationRole,
        text: &str,
    ) -> ConversationResult<()> {
        let content = message
            .parts
            .iter()
            .filter(|v| v.kind == ConversationPartKind::Text)
            .filter_map(|v| v.content_json.get("text").and_then(Value::as_str))
            .filter(|v| !v.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        let content = butler_core::public_text::trim_js_whitespace(&content).to_owned();
        let content_parts = message
            .parts
            .iter()
            .find(|v| v.kind == ConversationPartKind::MessageContent)
            .map(|v| &v.content_json);
        let expected = self.input.envelope.content_parts.as_ref();
        if message.message.turn_id.as_deref() != Some(&self.turn.id) || message.message.role != role
        {
            return Err(ConversationError::new(
                ConversationCode::ConversationSourceRefConflict,
                "conversation_source_ref_conflict",
            ));
        }
        if content != text
            || (role == ConversationRole::User
                && !self.input.envelope.resume
                && stringify_optional(content_parts)? != stringify_optional(expected)?)
        {
            butler_core::diagnostic!(
                "warning: conversation source content mismatch for {}",
                message.message.id
            );
        }
        let mut state = self.state.lock().await;
        match role {
            ConversationRole::User if state.request_message_id.is_none() => {
                state.request_message_id = Some(message.message.id);
            }
            ConversationRole::Assistant if state.public_assistant_message_id.is_none() => {
                state.public_assistant_message_id = Some(message.message.id);
            }
            ConversationRole::User | ConversationRole::Assistant => {}
            _ => {
                return Err(ConversationError::new(
                    ConversationCode::ConversationSourceRefRoleUnsupported,
                    "conversation_source_ref_role_unsupported",
                ));
            }
        }
        Ok(())
    }

    /// Appends a tool call (to the turn's tool message, created on first use)
    /// or a tool result (only once a tool message exists).
    async fn append_tool(&self, input: AppendToolInput<'_>) -> ConversationResult<()> {
        if input.kind == ConversationPartKind::ToolCall {
            return self.append_tool_call(input).await;
        }
        let mut state = self.state.lock().await;
        let Some(message) = state.tool_message_id.clone() else {
            return Ok(());
        };
        collect_evidence(&input.content_json, &mut state.evidence_refs);
        drop(state);
        self.input
            .store
            .append_tool_result(AppendToolPartInput {
                message_id: message,
                content_json: input.content_json,
                tool_call_id: input.tool_call_id,
                parent_tool_call_id: input.parent_tool_call_id,
                provider_shape: Some(input.provider_shape),
                status: Some(input.status),
            })
            .await?;
        Ok(())
    }

    async fn append_tool_call(&self, input: AppendToolInput<'_>) -> ConversationResult<()> {
        let AppendToolInput {
            kind,
            tool_call_id,
            parent_tool_call_id: parent,
            provider_shape: provider,
            content_json: content,
            status,
            event_kind,
        } = input;
        let existing = self.state.lock().await.tool_message_id.clone();
        let recorded = &self.input.origin;
        let origin = recorded.from_outside().then_some(recorded);
        let message_id = if let Some(message) = existing {
            self.input
                .store
                .append_tool_call(AppendToolPartInput {
                    message_id: message.clone(),
                    content_json: content,
                    tool_call_id: tool_call_id.clone(),
                    parent_tool_call_id: parent,
                    provider_shape: Some(provider),
                    status: Some(status),
                })
                .await?;
            message
        } else {
            let message = self
                .input
                .store
                .append_assistant_message(AppendMessageInput {
                    session_id: self.turn.session_id.clone(),
                    turn_id: Some(self.turn.id.clone()),
                    text: String::new(),
                    message_id: None,
                    role: ConversationRole::Assistant,
                    status: None,
                    visibility: None,
                    provenance: None,
                    source_gateway: Some(self.input.envelope.transport.clone()),
                    source_ref: Some(format!(
                        "{}:{event_kind}:{tool_call_id}",
                        self.input.turn_id
                    )),
                    origin_kind: connector_origin(recorded)
                        .then_some(ConversationOriginKind::Connector),
                    origin_ref: origin.and_then(|o| o.reference.clone()),
                    origin_reason: origin.map(|o| o.reason.clone()),
                    origin_version: origin.map(|o| o.version.clone()),
                    origin_evidence: origin.map(|o| o.evidence.clone()),
                    now: None,
                    parts: Some(vec![MessagePartInput {
                        kind,
                        content_json: content,
                        tool_call_id: Some(tool_call_id.clone()),
                        parent_tool_call_id: parent,
                        provider_shape: Some(provider),
                        status: Some(status),
                    }]),
                })
                .await?;
            message.message.id
        };
        let mut state = self.state.lock().await;
        state.tool_message_id.get_or_insert(message_id);
        state.known_tool_call_ids.insert(tool_call_id);
        Ok(())
    }
}

fn connector_origin(origin: &crate::conversation::ConversationOriginDecision) -> bool {
    origin.kind == ConversationOriginKind::Connector
        || origin.evidence.iter().any(|e| e.kind == "connector_taint")
}
