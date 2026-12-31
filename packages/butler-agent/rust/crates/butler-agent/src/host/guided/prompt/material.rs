#[path = "earlier_steps.rs"]
mod earlier_steps;

use super::{GuidedTextState, documents, phase_memory};
use butler_turn::btcc::{BtccError, GuidedInvocation, GuidedPhase, TurnRecord};
use serde_json::Value;

pub(super) const RESUME_EXCLUDED: &[&str] =
    &["history-heading", "recent-conversation", "earlier-steps"];

pub(super) struct Material {
    documents: documents::DocumentProjection,
    pub effects: String,
    pub canon: String,
    pub prior_tools: String,
    earlier_steps: Option<String>,
    pub attachments: String,
    pub work_stream: String,
    pub images: Vec<Value>,
}

pub(super) async fn read(
    state: &GuidedTextState,
    turn: &TurnRecord,
) -> Result<Material, BtccError> {
    let documents = documents::read(
        &state.documents,
        turn,
        state.response_language.clone(),
        None,
    )
    .await?;
    let prior = state
        .journal
        .recent_for_prompt(turn.turn_id.clone())
        .await
        .map_err(BtccError::from)?;
    let prior_tools = super::prior_tool::render(prior)?;
    let earlier_steps = earlier_steps::read(state, turn).await?;
    let effects = match state.work.context.as_ref() {
        Some(work) if !work.withheld && !work.read_outside => state
            .effects
            .list_for_work(work.work.work_id.clone(), None)
            .await
            .map_err(butler_turn::btcc::BtccError::from)?,
        _ => Vec::new(),
    };
    let effects = super::effect_context(&effects);
    let attachment_refs = super::attachments::source_refs(turn)?;
    let attachments = state
        .attachment_context
        .render(&attachment_refs, "User attachments")
        .await
        .map_err(|error| BtccError::relayed(error.code(), error.message()))?;
    let images = super::attachments::provider_images(turn);
    let canon = super::canon::section(state, turn).await?;
    let work_stream = work_stream_context(state, &turn.session_id, &turn.turn_id).await?;
    Ok(Material {
        documents,
        effects,
        canon,
        prior_tools,
        earlier_steps,
        attachments,
        work_stream,
        images,
    })
}

async fn work_stream_context(
    state: &GuidedTextState,
    session_id: &str,
    turn_id: &str,
) -> Result<String, BtccError> {
    let mut work_stream = if state.phase.execution_policy.tracking_mode == "none" {
        String::new()
    } else {
        let (_, marks_read) = state.journal.stored_text_marks(turn_id.to_owned()).await?;
        let mut projection = state
            .work_streams
            .prompt_context(
                session_id.to_owned(),
                state.phase.execution_policy.project_id.clone(),
                turn_id.to_owned(),
                marks_read,
            )
            .await?;
        let workers = state
            .subsessions
            .worker_prompt_lines(session_id.to_owned(), projection.worker_task_ids, turn_id)
            .await?;
        if !workers.is_empty() {
            projection.text.push_str("\nLinked Workers:\n");
            projection.text.push_str(&workers.join("\n"));
        }
        projection.text
    };
    let delegation = state
        .subsessions
        .latest_steward_prompt(session_id.to_owned(), turn_id)
        .await?;
    if !delegation.is_empty() {
        work_stream.push('\n');
        work_stream.push_str(&delegation);
    }
    Ok(work_stream)
}

impl Material {
    pub(super) fn push_earlier_steps(&self, entries: &mut super::diagnostics::Sections) {
        if let Some(text) = &self.earlier_steps {
            entries.push("earlier-steps", text.clone());
        }
    }
}

// Describe the selected bounded projection, never the discarded candidate.
type Render = ((String, Value, Option<String>), String, Value);

fn source(
    state: &GuidedTextState,
    turn: &TurnRecord,
    material: &Material,
    documents: &documents::DocumentProjection,
    budget_only: bool,
) -> Result<Render, BtccError> {
    Ok((
        super::source_prompt(turn, state, documents, material, budget_only)?,
        super::skill_instructions(state, documents),
        documents.instruction_components.clone(),
    ))
}

pub(super) async fn render(
    state: &GuidedTextState,
    invocation: GuidedInvocation<'_>,
    material: &Material,
) -> Result<Render, BtccError> {
    let turn = invocation.turn;
    let exact = source(state, turn, material, &material.documents, false)?;
    let excluded = state.continuation_budget_enabled
        && match state.phase.phase {
            GuidedPhase::Direct => {
                super::nonempty_array(turn, "mandatoryHotCacheRefs")
                    || super::nonempty_array(turn, "optionalHotCacheRefs")
            }
            GuidedPhase::ReadOnly => super::nonempty_array(turn, "optionalHotCacheRefs"),
            GuidedPhase::Execution => false,
        };
    if !excluded {
        return Ok(exact);
    }
    let documents = phase_documents(state, turn).await?;
    let candidate = source(state, turn, material, &documents, false)?;
    let candidate_budget = source(state, turn, material, &documents, true)?;
    let exact_budget = source(state, turn, material, &material.documents, true)?;
    if super::request_bytes(
        invocation,
        &candidate_budget.0.0,
        &candidate_budget.1,
        &state.butler_data,
    )? < super::request_bytes(
        invocation,
        &exact_budget.0.0,
        &exact_budget.1,
        &state.butler_data,
    )? {
        Ok(candidate)
    } else {
        Ok(exact)
    }
}

async fn phase_documents(
    state: &GuidedTextState,
    turn: &TurnRecord,
) -> Result<documents::DocumentProjection, BtccError> {
    let projected = phase_memory::read(&state.documents, turn, state.phase.phase.as_str()).await?;
    let empty = phase_memory::render(&projected, 0)?;
    let empty_documents = documents::read(
        &state.documents,
        turn,
        state.response_language.clone(),
        Some(&empty),
    )
    .await?;
    let fixed = super::memory_bytes(&empty_documents);
    if fixed > 12 * 1024 {
        return Err(too_large());
    }
    let selected = phase_memory::render(&projected, 12 * 1024 - fixed)?;
    let documents = documents::read(
        &state.documents,
        turn,
        state.response_language.clone(),
        Some(&selected),
    )
    .await?;
    if super::memory_bytes(&documents) > 12 * 1024 {
        return Err(too_large());
    }
    Ok(documents)
}

fn too_large() -> BtccError {
    BtccError::relayed(
        "phase_scoped_memory_projection_too_large",
        "phase_scoped_memory_projection_too_large",
    )
}
