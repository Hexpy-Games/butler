//! Structured questions share the durable decision lane and turn continuation.
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

use super::contracts::*;
use super::{identity, projection};
use crate::btcc::ScheduleRunContext;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UserQuestions {
    pub questions: Vec<UserQuestion>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UserQuestion {
    pub id: String,
    pub eyebrow: String,
    pub title: String,
    pub kind: QuestionKind,
    /// Empty for a text question.
    #[serde(default)]
    pub options: Vec<QuestionOption>,
    pub allow_custom: bool,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QuestionKind {
    Single,
    Multi,
    /// A free-text answer: no options, the card shows one input.
    Text,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QuestionOption {
    pub id: String,
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub recommended: bool,
    /// What the option does. The card has its own Skip and free input, so
    /// `skip` and `input` options are dropped before the question is stored.
    #[serde(default, skip_serializing_if = "OptionKind::is_answer")]
    pub kind: OptionKind,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OptionKind {
    /// A concrete answer.
    #[default]
    Answer,
    /// Set up a computer's SSH key with a password.
    PasswordSetup,
    /// Skip or answer later; the card's Skip covers it.
    Skip,
    /// "Type my own"; the card's free input covers it.
    Input,
}
impl OptionKind {
    #[expect(
        clippy::trivially_copy_pass_by_ref,
        reason = "serde skip_serializing_if borrows its field"
    )]
    fn is_answer(&self) -> bool {
        *self == Self::Answer
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UserQuestionAnswer {
    pub id: String,
    pub selected: Vec<String>,
    pub custom: Option<String>,
    #[serde(default)]
    pub skipped: bool,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case", deny_unknown_fields)]
pub enum UserQuestionResponse {
    Answered { answers: Vec<UserQuestionAnswer> },
    Deferred,
}

impl UserQuestions {
    /// What the card showed and what the user answered. Ids stay internal.
    fn shown_text(&self, answers: &[UserQuestionAnswer]) -> String {
        let mut parts = Vec::new();
        for question in &self.questions {
            let mut shown = vec![question.eyebrow.as_str(), question.title.as_str()];
            for option in &question.options {
                shown.push(option.label.as_str());
                if option.kind != OptionKind::PasswordSetup {
                    shown.extend(option.description.as_deref());
                }
            }
            parts.push(shown.join("\n"));
            if let Some(answer) = answers.iter().find(|answer| answer.id == question.id) {
                let labels = if answer.skipped {
                    vec!["skipped"]
                } else {
                    answer
                        .selected
                        .iter()
                        .filter_map(|id| question.options.iter().find(|option| &option.id == id))
                        .map(|option| option.label.as_str())
                        .chain(answer.custom.as_deref())
                        .collect::<Vec<_>>()
                };
                parts.push(format!("Answer: {}", labels.join(", ")));
            }
        }
        parts.join("\n")
    }

    /// Strict tool validation; callers return this error to the model for retry.
    pub fn validate(&self) -> Result<(), &'static str> {
        self.check(2)
    }
    /// A [`normalized`](Self::normalized) question may keep a single answer
    /// beside the card's free input once its skip/input options are dropped.
    pub fn validate_normalized(&self) -> Result<(), &'static str> {
        self.check(1)
    }
    fn check(&self, min_options: usize) -> Result<(), &'static str> {
        if !(1..=4).contains(&self.questions.len()) {
            return Err("Provide 1–4 questions.");
        }
        let mut ids = HashSet::new();
        for q in &self.questions {
            if !text(&q.id, 64)
                || !ids.insert(&q.id)
                || !text(&q.eyebrow, 64)
                || !text(&q.title, 2048)
            {
                return Err("Questions need unique ids, a short eyebrow and a nonempty title.");
            }
            if q.kind == QuestionKind::Text && !q.options.is_empty() {
                return Err("A text question takes no options; the card shows one input.");
            }
            // After normalization one answer plus the card's free input is still a pick.
            let choices = q.options.len() + usize::from(q.allow_custom);
            if q.kind != QuestionKind::Text
                && (!(min_options..=6).contains(&q.options.len()) || choices < 2)
            {
                return Err("Each single or multi question needs 2–6 options.");
            }
            let mut options = HashSet::new();
            for option in &q.options {
                if !text(&option.id, 64)
                    || !options.insert(&option.id)
                    || !text(&option.label, 512)
                    || option.description.as_ref().is_some_and(|s| !text(s, 2048))
                {
                    return Err("Options need unique ids and nonempty labels and descriptions.");
                }
            }
        }
        Ok(())
    }
    /// The card always offers Skip and free input, so options of those kinds are
    /// dropped: a dropped `input` option turns free input on, and a question left
    /// with no concrete answer becomes a text question. The rule is structural
    /// (the option's own kind), so it holds in every language.
    #[must_use]
    pub fn normalized(mut self) -> Self {
        for q in &mut self.questions {
            if q.options.iter().any(|o| o.kind == OptionKind::Input) {
                q.allow_custom = true;
            }
            q.options
                .retain(|o| matches!(o.kind, OptionKind::Answer | OptionKind::PasswordSetup));
            if q.kind == QuestionKind::Text || q.options.is_empty() {
                q.kind = QuestionKind::Text;
                q.options.clear();
                q.allow_custom = true;
            } else if q.options.len() == 1 {
                // A lone answer still needs a second choice: the free input.
                q.allow_custom = true;
            }
        }
        self
    }
    pub(super) fn validate_answer(&self, response: &UserQuestionResponse) -> AuthorityResult<()> {
        let UserQuestionResponse::Answered { answers } = response else {
            return Ok(());
        };
        let invalid = || AuthorityError::policy("question_answer_invalid");
        if answers.len() != self.questions.len() {
            return Err(invalid());
        }
        let mut ids = HashSet::new();
        for answer in answers {
            let q = self
                .questions
                .iter()
                .find(|q| q.id == answer.id)
                .ok_or_else(invalid)?;
            let mut selected = HashSet::new();
            if !ids.insert(&answer.id)
                || answer
                    .selected
                    .iter()
                    .any(|id| !selected.insert(id) || !q.options.iter().any(|o| &o.id == id))
                || (q.kind != QuestionKind::Multi && answer.selected.len() > 1)
                || answer
                    .custom
                    .as_ref()
                    .is_some_and(|s| !q.allow_custom || !text(s, 4096))
                || (answer.skipped && (!answer.selected.is_empty() || answer.custom.is_some()))
                || (!answer.skipped && answer.selected.is_empty() && answer.custom.is_none())
            {
                return Err(invalid());
            }
        }
        Ok(())
    }
}
pub(in crate::btcc) fn question_followup_text(message: &str, include_question: bool) -> String {
    let mut lines = message.lines().rev();
    let answers = match serde_json::from_str(lines.next().unwrap_or_default()) {
        Ok(UserQuestionResponse::Answered { answers }) => answers,
        _ => Vec::new(),
    };
    if include_question
        && let Ok(questions) = serde_json::from_str(lines.next().unwrap_or_default())
    {
        return UserQuestions::shown_text(&questions, &answers);
    }
    answers
        .into_iter()
        .filter_map(|answer| answer.custom)
        .collect::<Vec<_>>()
        .join("\n")
}

fn text(s: &str, max: usize) -> bool {
    !s.trim().is_empty() && s.chars().count() <= max
}

/// The exact tool occurrence asking the owner, independent of Work/Plan permissions.
pub struct QuestionBinding {
    pub executable: Option<String>,
    pub owner_session_id: String,
    pub source_session_id: String,
    pub turn_id: String,
    pub call_id: String,
    pub slot: Option<String>,
    pub model_ref: String,
    pub reasoning_effort: String,
    /// The permission the asking call runs under.
    pub access_mode: crate::btcc::AccessMode,
}
pub fn question_request_ref(turn_id: &str, call_id: &str) -> String {
    format!("question-ref-{}", question_digest(turn_id, call_id, None))
}
pub fn question_slot_request_ref(turn_id: &str, call_id: &str, slot: &str) -> String {
    format!(
        "question-ref-{}",
        question_digest(turn_id, call_id, Some(slot))
    )
}
fn question_digest(turn_id: &str, call_id: &str, slot: Option<&str>) -> String {
    let input = match slot {
        None => format!("ask_user\0{turn_id}\0{call_id}"),
        Some(slot) => format!("ask_user\0{turn_id}\0{call_id}\0{slot}"),
    };
    identity::digest(&input)
}

impl PrincipalAuthority {
    pub async fn ask_user(
        &self,
        binding: QuestionBinding,
        questions: UserQuestions,
    ) -> AuthorityResult<AuthorityAdmissionResult> {
        self.ask_user_with_wait(binding, questions, true).await
    }
    pub async fn ask_user_with_wait(
        &self,
        binding: QuestionBinding,
        questions: UserQuestions,
        wait: bool,
    ) -> AuthorityResult<AuthorityAdmissionResult> {
        questions
            .validate_normalized()
            .map_err(|_| AuthorityError::policy("question_input_invalid"))?;
        let collation = self.collation.clone();
        let now = (self.clock)();
        self.in_lane(move |repo| {
            let sha = question_digest(&binding.turn_id, &binding.call_id, binding.slot.as_deref());
            if let Some(record) = repo.find_identity(&sha)? {
                if record.owner_session_id != binding.owner_session_id
                    || record.source_session_id != binding.source_session_id
                    || record.close_reason.is_some()
                {
                    return Err(AuthorityError::policy("authority_request_not_found"));
                }
                if record.normalized_input_json
                    != identity::canonical(
                        &serde_json::to_value(&questions)
                            .map_err(|_| AuthorityError::policy("question_input_invalid"))?,
                        &collation,
                    )?
                {
                    return Err(AuthorityError::policy("authority_slot_identity_mismatch"));
                }
                return projection::admission(&record, &collation);
            }
            if repo.has_open_question(&binding.owner_session_id)? {
                return Err(AuthorityError::policy("question_card_open"));
            }
            let mode = binding.access_mode.clone();
            let mut record = question_record(binding, questions, sha, now, &collation)?;
            if !wait {
                record.decision = RequestDecision::Modified;
                record.private_alternative_input = Some(r#"{"status":"deferred"}"#.into());
            }
            repo.insert(&record, &mode, None)?;
            projection::admission(&record, &collation)
        })
        .await
    }
}
fn question_record(
    b: QuestionBinding,
    questions: UserQuestions,
    sha: String,
    now: String,
    collation: &butler_core::locale::LocaleCollation,
) -> AuthorityResult<AuthorityRecord> {
    let input = serde_json::to_value(questions)
        .map_err(|_| AuthorityError::policy("question_input_invalid"))?;
    let schedule_client_message_id = format!("question-answer-{sha}");
    Ok(AuthorityRecord {
        reusable: true,
        request_id: format!("question-{sha}"),
        request_ref: format!("question-ref-{sha}"),
        identity_sha256: sha,
        owner_session_id: b.owner_session_id,
        source_session_id: b.source_session_id,
        source_turn_id: b.turn_id,
        source_call_id: Some(b.call_id.clone()),
        // Questions have no reviewed operation or permission scope. The occurrence is the slot.
        source_work_id: String::new(),
        workspace_path: String::new(),
        plan_revision_id: String::new(),
        action_key: match b.slot {
            None => b.call_id,
            Some(slot) => format!("{}:{slot}", b.call_id),
        },
        authority_generation: 1,
        capability: "ask_user".into(),
        normalized_target: "user".into(),
        normalized_input_json: identity::canonical(&input, collation)?,
        folder_offer: None,
        model_ref: b.model_ref,
        reasoning_effort: b.reasoning_effort,
        // Preserve the deployed table CHECK; the capability identifies the question subtype.
        category: "reviewed_effect".into(),
        reason: "Answer questions".into(),
        executable: b.executable.unwrap_or_else(|| "ask_user".into()),
        command_count: 1,
        decision: RequestDecision::Pending,
        allow_scope: "once".into(),
        schedule_client_message_id,
        schedule_input_text: String::new(),
        private_alternative_input: None,
        outcome: RequestOutcome::Pending,
        outcome_receipt_json: None,
        close_reason: None,
        close_scope: None,
        closed_at: None,
        created_at: now.clone(),
        updated_at: now,
    })
}

impl AuthorityStoredExecution {
    pub fn question_response(&self) -> AuthorityResult<UserQuestionResponse> {
        if self.capability != "ask_user" {
            return Err(AuthorityError::policy("question_answer_invalid"));
        }
        serde_json::from_str(self.alternative_input.as_deref().unwrap_or(""))
            .map_err(|_| AuthorityError::policy("authority_request_corrupt"))
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct AnsweredQuestion {
    pub request_ref: String,
    pub source_turn_id: String,
    pub updated_at: String,
    pub questions: UserQuestions,
    pub response: UserQuestionResponse,
}
impl PrincipalAuthority {
    /// A fresh session projection, read in one WAL snapshot. Only pending
    /// requests and answers belonging to visible turns are hydrated and decoded.
    pub async fn session_requests(
        &self,
        owner: String,
        turns: Vec<String>,
    ) -> AuthorityResult<(Vec<AuthorityRequestProjection>, Vec<AnsweredQuestion>)> {
        let collation = self.collation.clone();
        let (pending, answers) = self
            .storage
            .authority_session_requests(owner, turns)
            .await
            .map_err(|error| AuthorityError::storage(error.code(), error.message()))??;
        let pending = pending
            .iter()
            .map(|record| projection::request(record, &collation))
            .collect::<AuthorityResult<Vec<_>>>()?;
        let answers = answers
            .into_iter()
            .map(answered_question)
            .collect::<AuthorityResult<Vec<_>>>()?;
        Ok((pending, answers))
    }
}

fn answered_question(r: AuthorityRecord) -> AuthorityResult<AnsweredQuestion> {
    let corrupt = || AuthorityError::policy("authority_request_corrupt");
    Ok(AnsweredQuestion {
        request_ref: r.request_ref,
        source_turn_id: r.source_turn_id,
        updated_at: r.updated_at,
        questions: serde_json::from_str(&r.normalized_input_json).map_err(|_| corrupt())?,
        response: chat_response(
            serde_json::from_str::<serde_json::Value>(
                r.outcome_receipt_json
                    .as_deref()
                    .or(r.private_alternative_input.as_deref())
                    .unwrap_or(""),
            )
            .map_err(|_| corrupt())?,
        )?,
    })
}

fn chat_response(value: serde_json::Value) -> AuthorityResult<UserQuestionResponse> {
    let value =
        if value.get("status").and_then(serde_json::Value::as_str) == Some("resolved_in_chat") {
            value
                .get("response")
                .cloned()
                .ok_or_else(|| AuthorityError::policy("authority_request_corrupt"))?
        } else {
            value
        };
    serde_json::from_value(value).map_err(|_| AuthorityError::policy("authority_request_corrupt"))
}

pub(super) fn answer_deferred(
    repo: &mut dyn AuthorityRepository,
    record: &AuthorityRecord,
    response: &UserQuestionResponse,
    collation: &butler_core::locale::LocaleCollation,
    clock: &dyn Fn() -> String,
) -> AuthorityResult<AuthorityDecisionResult> {
    if *response == UserQuestionResponse::Deferred {
        return projection::decision(record);
    }
    let raw = identity::canonical(
        &serde_json::to_value(response)
            .map_err(|_| AuthorityError::policy("question_answer_invalid"))?,
        collation,
    )?;
    if record
        .outcome_receipt_json
        .as_deref()
        .is_some_and(|existing| existing != raw)
    {
        return Err(AuthorityError::policy("authority_decision_conflict"));
    }
    if record.outcome_receipt_json.is_none() {
        repo.record_question_followup(&record.request_ref, &raw, &clock())?;
    }
    let stored = repo
        .find_ref(&record.request_ref)?
        .ok_or_else(|| AuthorityError::policy("authority_request_not_found"))?;
    projection::decision(&stored)
}

impl PrincipalAuthority {
    pub async fn question_origin(
        &self,
        request_ref: String,
    ) -> AuthorityResult<Option<ScheduleRunContext>> {
        self.in_lane(move |repo| repo.question_origin(&request_ref))
            .await
    }

    pub async fn settle_question_followup(&self, request_ref: String) -> AuthorityResult<()> {
        self.in_lane(move |repo| repo.settle_question_followup(&request_ref))
            .await
    }
}
