//! Content-free digests of the exact bounded material sent to the provider.
use super::GuidedTextState;
use butler_turn::btcc::{ContextDocumentRead, GuidedInvocation, TurnRecord, UsageAttribution};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

#[derive(Default)]
pub(super) struct Sections {
    text: Vec<(String, String)>,
    digests: Vec<Value>,
    current_result: Option<String>,
    results: butler_turn::btcc::ResultProjection,
}

impl Sections {
    pub(super) fn for_turn(turn: &TurnRecord) -> Self {
        Self {
            current_result: butler_turn::btcc::ResultProjection::result_id(&turn.original_message)
                .map(|_| turn.original_message.clone()),
            ..Default::default()
        }
    }

    pub(super) fn push(&mut self, id: &str, mut text: String) {
        if id == "work-stream" {
            text = self.snapshot(text);
        }
        if let Some(body) = &self.current_result
            && text.contains(body)
        {
            let projected = self.results.project(body);
            text = text.replace(body, &projected);
        }
        self.digests.push(digest(id, &text));
        self.text.push((id.to_owned(), text));
    }

    fn snapshot(&mut self, text: String) -> String {
        let Some((prefix, raw)) = text.rsplit_once("\nprior_result: ") else {
            return text;
        };
        let Ok(result) = serde_json::from_str::<Value>(raw) else {
            return text;
        };
        let Some(id) = result.get("result_id").and_then(Value::as_str) else {
            return text;
        };
        let summary = result
            .get("summary")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let evidence = result
            .get("evidence")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let old = format!("summary: {summary}\n{evidence}");
        let new = format!(
            "{}\n{evidence}",
            butler_core::json::one_line(&serde_json::json!({"summary": summary}))
        );
        let current = self
            .current_result
            .as_deref()
            .and_then(butler_turn::btcc::ResultProjection::result_id)
            == Some(id);
        let carried = self.results.contains(id)
            || current
            || self.text.iter().any(|(_, section)| {
                section.contains(&format!("result_id: {id}\n"))
                    && (section.contains(&old) || section.contains(&new))
            });
        if carried {
            format!("{prefix}\nprior_result_ref: {id}")
        } else {
            self.results.remember(id);
            text
        }
    }

    pub(super) fn documents(
        &mut self,
        documents: &super::documents::DocumentProjection,
        stage: Option<super::documents::Stage>,
    ) {
        if (stage.is_none() || stage == Some(super::documents::Stage::Stable))
            && !documents.project_instructions.is_empty()
        {
            self.push(
                "project-instructions",
                documents.project_instructions.clone(),
            );
        }
        for section in documents
            .sections
            .iter()
            .filter(|section| stage.is_none_or(|stage| section.stage == stage))
        {
            self.push(&section.id, section.text.clone());
        }
    }

    pub(super) fn current_request(&mut self, turn: &TurnRecord) {
        self.push(
            "current-request",
            format!(
                "{}\n{}{}",
                // A resumed user request remains a user request even while a
                // worker suspension is recorded. Label the actual input identity.
                if turn
                    .context
                    .get("subsessionResult")
                    .is_some_and(Value::is_object)
                {
                    "## Delegated result\nfrom: delegated task"
                } else if turn
                    .original_message_id
                    .starts_with("worker-result-message:")
                {
                    "## Delegated result\nfrom: background worker"
                } else {
                    "## Current request"
                },
                turn.original_message,
                super::attachments::editor_note(turn)
            ),
        );
    }

    pub(super) fn text_without(&self, ids: &[&str]) -> String {
        self.text
            .iter()
            .filter(|(id, _)| !ids.contains(&id.as_str()))
            .map(|(_, text)| text.as_str())
            .collect::<Vec<_>>()
            .join("\n\n")
    }

    pub(super) fn finish(self) -> (String, Value) {
        (self.text_without(&[]), Value::Array(self.digests))
    }
}

fn digest(id: &str, text: &str) -> Value {
    let mut section = json!({"id": id, "bytes": text.len()});
    if system_authored(id) {
        section["sha256"] = hash(text).into();
    }
    section
}

fn system_authored(id: &str) -> bool {
    matches!(
        id,
        "history-heading"
            | "current-turn-heading"
            | "delegated-tools"
            | "runtime-state"
            | "role"
            | "chats-reply-rules"
            | "runtime-system-contract"
    )
}

fn hash(text: &str) -> String {
    format!("{:x}", Sha256::digest(text.as_bytes()))
}

pub(super) fn instruction_components(documents: &[ContextDocumentRead]) -> Value {
    let content = |ids: &[&str]| {
        documents
            .iter()
            .filter(|document| ids.contains(&document.source_id.as_str()))
            .map(|document| butler_core::public_text::trim_js_whitespace(&document.content))
            .filter(|text| !text.is_empty())
            .collect::<Vec<_>>()
            .join("\n\n")
    };
    let size = |ids: &[&str]| json!({"bytes":content(ids).len()});
    json!({
        "persona": size(&["active-persona-reminder", "personalization-profile", "profile-projection", "turn-personalization-profile"]),
        "onboarding": hash(&content(&["first-chat-onboarding"])),
        "reminders": size(&["active-persona-reminder"]),
    })
}

pub(super) fn trigger(turn: &TurnRecord) -> &'static str {
    if turn
        .context
        .get("subsessionResult")
        .is_some_and(Value::is_object)
    {
        "steward-result"
    } else if turn
        .original_message_id
        .starts_with("worker-result-message:")
    {
        "worker-result"
    } else if turn.wake_identity.is_some() {
        "authorized-wake"
    } else if turn.suspension == Some(butler_turn::btcc::SuspensionReason::WaitingForWorker) {
        "worker-result"
    } else if turn.authority_continuation.is_some() {
        "authority-resume"
    } else {
        "user"
    }
}

pub(super) fn request_usage(
    turn: &TurnRecord,
    state: &GuidedTextState,
    invocation: GuidedInvocation<'_>,
    sections: Value,
    prompt: &str,
    components: Value,
) -> UsageAttribution {
    let mut diagnostics =
        serde_json::json!({"sourcePromptBytes": prompt.len(), "trigger": trigger(turn)});
    diagnostics["inputSections"] = sections;
    diagnostics["instructionComponents"] = components;
    UsageAttribution {
        usage_root: state
            .phase
            .execution_policy
            .usage_root(&turn.session_id)
            .map(str::to_owned),
        usage_role: Some(state.phase.execution_policy.usage_role().into()),
        prompt_diagnostics: Some(diagnostics),
        session_kind: Some(
            if state.phase.execution_policy.role.as_str() == "butler" {
                "parent"
            } else {
                "delegated"
            }
            .into(),
        ),
        turn_id: turn.turn_id.clone(),
        phase: state.phase.phase.as_str().into(),
        reasoning_effort: Some(invocation.model_execution.selected_reasoning_effort()),
        round_index: None,
    }
}
