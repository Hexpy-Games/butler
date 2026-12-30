//! Model snake_case arguments translated at the source Work tool boundary.

/// Why a durable Work tool call's arguments were rejected. `Display` is the
/// message returned to the model.
#[derive(Debug, thiserror::Error)]
pub(super) enum WorkArgumentError {
    /// The tool name is not a durable Work tool.
    #[error("Unsupported Work tool: {0}")]
    UnsupportedTool(String),
    /// A required field is missing or blank.
    #[error("Work update requires {0}")]
    Required(String),
    /// A field must be an array.
    #[error("Work update requires {0} to be an array")]
    NotArray(String),
    /// An array field must not be empty.
    #[error("Work update requires at least one {0} entry")]
    Empty(String),
    /// A field must be an object.
    #[error("Work update requires {0} to be an object")]
    NotObject(String),
    /// A field must be a boolean.
    #[error("Work update requires {0} to be boolean")]
    NotBoolean(String),
    /// `execution_mode` is not one of the supported modes.
    #[error("Work Plan requires execution_mode to be direct, steward or workers")]
    ExecutionMode,
    /// A disposition's `action_updates` is not an array.
    #[error("Work disposition requires action_updates to be an array")]
    DispositionUpdatesNotArray,
    /// An enumerated value is not supported; the first field names the kind.
    #[error("Unsupported Work {0}: {1}")]
    Unsupported(&'static str, String),
}

use serde_json::{Map, Value, json};

use butler_turn::btcc::{
    ActionProgress, ActionStatus, CapabilityHandoff, CheckpointInput, ContinueWorkInput,
    CorrectionScope, DispositionActionUpdate, DispositionInput, DispositionStatus, ExecutionMode,
    PLAN_INTENT_LINES, PlanAction, ReplacePlanInput, ReviewInput, ReviewSubject, ReviewVerdict,
    StartWorkInput, WorkTurnScope,
};

pub(super) enum Command {
    Start(StartWorkInput),
    Continue(ContinueWorkInput),
    Replace(ReplacePlanInput),
    Checkpoint(CheckpointInput),
    Review(ReviewInput),
    Disposition(DispositionInput),
}

pub(super) fn command(
    name: &str,
    args: &Map<String, Value>,
    scope: WorkTurnScope,
    mutation_call_id: &str,
    prior_tool_call_ids: &[String],
    expected_material_fingerprint: Option<&str>,
) -> Result<Command, WorkArgumentError> {
    let id = mutation_call_id.to_owned();
    let backfill = (!prior_tool_call_ids.is_empty()).then(|| prior_tool_call_ids.to_vec());
    Ok(match name {
        "start_work" => Command::Start(StartWorkInput {
            scope,
            mutation_call_id: id,
            objective: required(args.get("objective"), "objective")?,
            backfill_tool_call_ids: backfill,
        }),
        "continue_work" => Command::Continue(ContinueWorkInput {
            action_key: args
                .get("action_key")
                .map(|v| required(Some(v), "action_key"))
                .transpose()?,
            scope,
            mutation_call_id: id,
            work_id: required(args.get("work_id"), "work_id")?,
            backfill_tool_call_ids: backfill,
        }),
        "replace_work_plan" => replace(args, scope, id, backfill)?,
        "record_work_checkpoint" => Command::Checkpoint(CheckpointInput {
            current_action_key: args
                .get("current_action_key")
                .map(|v| required(Some(v), "current_action_key"))
                .transpose()?,
            scope,
            mutation_call_id: id,
            next_stage: None,
            action_updates: Some(action_updates(args.get("action_updates"))?),
            public_summary: optional(args.get("public_summary")),
            next_step: optional(args.get("next_step")),
        }),
        "record_work_review" => Command::Review(ReviewInput {
            scope,
            mutation_call_id: id,
            subject: review_subject(args.get("subject"))?,
            verdict: review_verdict(args.get("verdict"))?,
            summary: required(args.get("summary"), "summary")?,
            corrections: strings(args.get("corrections"), "corrections")?,
            action_updates: Some(action_updates(args.get("action_updates"))?),
            correction_scope: correction_scope(args.get("correction_scope"))?,
            next_stage: None,
        }),
        "record_work_disposition" => Command::Disposition(DispositionInput {
            scope,
            mutation_call_id: id,
            work_id: required(args.get("work_id"), "work_id")?,
            disposition: disposition(args.get("disposition"))?,
            summary: required(args.get("summary"), "summary")?,
            action_updates: Some(disposition_updates(args.get("action_updates"))?),
            remaining_actions: Some(strings(args.get("remaining_actions"), "remaining_actions")?),
            next_condition: handoff_condition(args)?,
            evidence_refs: backfill.clone(),
            followups: Some(strings(args.get("followups"), "followups")?),
            backfill_tool_call_ids: backfill,
            expected_material_fingerprint: expected_material_fingerprint.map(str::to_owned),
            runtime_owned_open_generation: None,
        }),
        _ => return Err(WorkArgumentError::UnsupportedTool(name.to_owned())),
    })
}

// The existing next-condition column retains this typed continuation across restarts.
fn handoff_condition(args: &Map<String, Value>) -> Result<Option<String>, WorkArgumentError> {
    let Some(value) = args.get("capability_handoff") else {
        let next_condition = optional(args.get("next_condition"));
        // Check the value after storage trims it.
        if next_condition
            .as_deref()
            .map(str::trim)
            .and_then(CapabilityHandoff::from_condition)
            .is_some()
        {
            return Err(WorkArgumentError::Required(
                "capability_handoff for a tool request".into(),
            ));
        }
        return Ok(next_condition);
    };
    if args.get("disposition").and_then(Value::as_str) != Some("blocked") {
        return Err(WorkArgumentError::Required(
            "blocked capability handoff".into(),
        ));
    }
    let handoff: CapabilityHandoff = serde_json::from_value(value.clone())
        .map_err(|_| WorkArgumentError::Required("valid capability_handoff".into()))?;
    if butler_core::tool_protocol::ToolName::parse(&handoff.requested_action.tool_name).is_none() {
        return Err(WorkArgumentError::Required("known requested tool".into()));
    }
    serde_json::to_string(&handoff)
        .map(Some)
        .map_err(|_| WorkArgumentError::Required("serializable capability_handoff".into()))
}

fn trim(value: &str) -> &str {
    butler_core::public_text::trim_js_whitespace(value)
}
fn required(value: Option<&Value>, field: &str) -> Result<String, WorkArgumentError> {
    value
        .and_then(Value::as_str)
        .map(trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
        .ok_or_else(|| WorkArgumentError::Required(field.to_owned()))
}
fn optional(value: Option<&Value>) -> Option<String> {
    value
        .and_then(Value::as_str)
        .map(trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
}
fn array<'a>(value: Option<&'a Value>, field: &str) -> Result<&'a [Value], WorkArgumentError> {
    match value {
        None => Ok(&[]),
        Some(Value::Array(values)) => Ok(values),
        _ => Err(WorkArgumentError::NotArray(field.to_owned())),
    }
}
fn nonempty_array<'a>(
    value: Option<&'a Value>,
    field: &str,
) -> Result<&'a [Value], WorkArgumentError> {
    match value {
        Some(Value::Array(values)) if !values.is_empty() => Ok(values),
        _ => Err(WorkArgumentError::Empty(field.to_owned())),
    }
}
fn strings(value: Option<&Value>, field: &str) -> Result<Vec<String>, WorkArgumentError> {
    array(value, field)?
        .iter()
        .enumerate()
        .map(|(index, item)| required(Some(item), &format!("{field}[{index}]")))
        .collect()
}
fn object<'a>(value: &'a Value, field: &str) -> Result<&'a Map<String, Value>, WorkArgumentError> {
    value
        .as_object()
        .ok_or_else(|| WorkArgumentError::NotObject(field.to_owned()))
}
fn boolean(value: Option<&Value>, field: &str) -> Result<bool, WorkArgumentError> {
    match value {
        None => Ok(false),
        Some(Value::Bool(value)) => Ok(*value),
        _ => Err(WorkArgumentError::NotBoolean(field.to_owned())),
    }
}
/// The Plan's checks plus its Conception and presentation decision. The
/// Conception becomes `Goal:`/`Deliver:`/`Next:`/`Assumed:` lines (see
/// `intent_lines`) and the presentation decision one `Presentation:` line, so
/// both travel with the Plan: delegated children receive them among their
/// acceptance criteria and the reporting round reads them from the Work. A
/// revision's intent or decision replaces the previous lines; a revision
/// without intent keeps the current Plan's intent lines.
fn planned_checks(args: &Map<String, Value>) -> Result<Vec<String>, WorkArgumentError> {
    let mut checks = strings(args.get("checks"), "checks")?;
    intent_lines(args, &mut checks)?;
    let Some(value) = args.get("presentation") else {
        return Ok(checks);
    };
    let mut blocks = Vec::new();
    for (index, item) in array(Some(value), "presentation")?.iter().enumerate() {
        let block = required(Some(item), &format!("presentation[{index}]"))?;
        if !PRESENTATION.contains(&block.as_str()) {
            return Err(WorkArgumentError::Unsupported("presentation", block));
        }
        if !blocks.contains(&block) {
            blocks.push(block);
        }
    }
    checks.retain(|check| !check.starts_with(PRESENTATION_LINE));
    if !blocks.is_empty() {
        checks.push(format!("{PRESENTATION_LINE} {}", blocks.join(", ")));
    }
    Ok(checks)
}

/// The Plan's Conception: the goal, the deliverables it implies, the likely
/// next request and the assumptions made instead of asking, recorded as
/// `Goal:`/`Deliver:`/`Next:`/`Assumed:` check lines so they travel with the
/// Plan to delegated children beside the unchanged request. A revision's
/// intent replaces the previous lines; a revision without one keeps the
/// current Plan's lines (`DurableWorkService::replace_plan`).
fn intent_lines(
    args: &Map<String, Value>,
    checks: &mut Vec<String>,
) -> Result<(), WorkArgumentError> {
    let Some(value) = args.get("intent") else {
        return Ok(());
    };
    let intent = object(value, "intent")?;
    checks.retain(|check| !PLAN_INTENT_LINES.iter().any(|line| check.starts_with(line)));
    for (index, (field, line)) in INTENT_FIELDS.iter().zip(PLAN_INTENT_LINES).enumerate() {
        match intent.get(*field) {
            None if index > 0 => {}
            value => checks.push(format!(
                "{line} {}",
                required(value, &format!("intent.{field}"))?
            )),
        }
    }
    Ok(())
}

const INTENT_FIELDS: [&str; 4] = ["goal", "deliver", "next", "assume"];

const PRESENTATION: [&str; 7] = [
    "text", "cards", "table", "gallery", "facts", "metrics", "chart",
];
const PRESENTATION_LINE: &str = "Presentation:";

fn execution_mode(value: Option<&Value>) -> Result<ExecutionMode, WorkArgumentError> {
    match value.and_then(Value::as_str) {
        Some("direct") => Ok(ExecutionMode::Direct),
        Some("steward") => Ok(ExecutionMode::Steward),
        Some("workers") => Ok(ExecutionMode::Workers),
        _ => Err(WorkArgumentError::ExecutionMode),
    }
}
fn action(value: &Value, index: usize) -> Result<PlanAction, WorkArgumentError> {
    let record = object(value, &format!("actions[{index}]"))?;
    let key = required(
        record.get("action_key"),
        &format!("actions[{index}].action_key"),
    )?;
    let effect = record
        .get("effect")
        .map(|effect| {
            let effect = object(effect, &format!("actions[{index}].effect"))?;
            Ok::<_, WorkArgumentError>(json!({
                "capability":required(effect.get("capability"), &format!("actions[{index}].effect.capability"))?,
                "target":required(effect.get("target"), &format!("actions[{index}].effect.target"))?,
            }))
        })
        .transpose()?;
    Ok(PlanAction {
        action_key: key.clone(),
        description: optional(record.get("description")).unwrap_or(key),
        dependency_keys: strings(
            record.get("dependency_keys"),
            &format!("actions[{index}].dependency_keys"),
        )?,
        effect,
    })
}
fn status(value: Option<&Value>, field: &str) -> Result<ActionStatus, WorkArgumentError> {
    let status = required(value, field)?;
    match status.as_str() {
        "pending" => Ok(ActionStatus::Pending),
        "active" => Ok(ActionStatus::Active),
        "done" => Ok(ActionStatus::Done),
        "blocked" => Ok(ActionStatus::Blocked),
        "skipped" => Ok(ActionStatus::Skipped),
        _ => Err(WorkArgumentError::Unsupported(
            "action status",
            status.clone(),
        )),
    }
}
fn action_updates(value: Option<&Value>) -> Result<Vec<ActionProgress>, WorkArgumentError> {
    array(value, "action_updates")?
        .iter()
        .enumerate()
        .map(|(index, item)| {
            let item = object(item, &format!("action_updates[{index}]"))?;
            Ok(ActionProgress {
                action_key: required(
                    item.get("action_key"),
                    &format!("action_updates[{index}].action_key"),
                )?,
                status: status(
                    item.get("status"),
                    &format!("action_updates[{index}].status"),
                )?,
                note: optional(item.get("note")),
            })
        })
        .collect()
}
fn disposition_updates(
    value: Option<&Value>,
) -> Result<Vec<DispositionActionUpdate>, WorkArgumentError> {
    let values = match value {
        None => &[][..],
        Some(Value::Array(values)) => values.as_slice(),
        _ => return Err(WorkArgumentError::DispositionUpdatesNotArray),
    };
    values
        .iter()
        .enumerate()
        .map(|(index, item)| {
            let item = object(item, &format!("action_updates[{index}]"))?;
            let text = required(
                item.get("status"),
                &format!("action_updates[{index}].status"),
            )?;
            let parsed = match text.as_str() {
                "done" => ActionStatus::Done,
                "skipped" => ActionStatus::Skipped,
                "blocked" => ActionStatus::Blocked,
                _ => {
                    return Err(WorkArgumentError::Unsupported(
                        "disposition action status",
                        text.clone(),
                    ));
                }
            };
            Ok(DispositionActionUpdate {
                action_key: required(
                    item.get("action_key"),
                    &format!("action_updates[{index}].action_key"),
                )?,
                status: parsed,
                note: optional(item.get("note")),
            })
        })
        .collect()
}
fn review_subject(value: Option<&Value>) -> Result<ReviewSubject, WorkArgumentError> {
    let subject = required(value, "subject")?;
    match subject.as_str() {
        "plan" => Ok(ReviewSubject::Plan),
        "result" => Ok(ReviewSubject::Result),
        "completion" => Ok(ReviewSubject::Completion),
        _ => Err(WorkArgumentError::Unsupported(
            "review subject",
            subject.clone(),
        )),
    }
}
fn review_verdict(value: Option<&Value>) -> Result<ReviewVerdict, WorkArgumentError> {
    let verdict = required(value, "verdict")?;
    match verdict.as_str() {
        "accept" => Ok(ReviewVerdict::Accept),
        "revise" => Ok(ReviewVerdict::Revise),
        "partial" => Ok(ReviewVerdict::Partial),
        _ => Err(WorkArgumentError::Unsupported(
            "review verdict",
            verdict.clone(),
        )),
    }
}
fn correction_scope(value: Option<&Value>) -> Result<Option<CorrectionScope>, WorkArgumentError> {
    let Some(value) = optional(value) else {
        return Ok(None);
    };
    match value.as_str() {
        "planning" => Ok(Some(CorrectionScope::Planning)),
        "execution" => Ok(Some(CorrectionScope::Execution)),
        _ => Err(WorkArgumentError::Unsupported(
            "correction scope",
            value.clone(),
        )),
    }
}
fn disposition(value: Option<&Value>) -> Result<DispositionStatus, WorkArgumentError> {
    let value = required(value, "disposition")?;
    match value.as_str() {
        "completed" => Ok(DispositionStatus::Completed),
        "open" => Ok(DispositionStatus::Open),
        "blocked" => Ok(DispositionStatus::Blocked),
        _ => Err(WorkArgumentError::Unsupported("disposition", value.clone())),
    }
}

fn replace(
    args: &Map<String, Value>,
    scope: WorkTurnScope,
    id: String,
    backfill: Option<Vec<String>>,
) -> Result<Command, WorkArgumentError> {
    let actions = nonempty_array(args.get("actions"), "actions")?
        .iter()
        .enumerate()
        .map(|(index, value)| action(value, index))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Command::Replace(ReplacePlanInput {
        subjects: subjects(args.get("subjects"))?,
        scope,
        mutation_call_id: id,
        start_new: Some(boolean(args.get("start_new"), "start_new")?),
        backfill_tool_call_ids: backfill,
        objective: required(args.get("objective"), "objective")?,
        governing_refs: Some(strings(args.get("governing_refs"), "governing_refs")?),
        execution_mode: Some(execution_mode(args.get("execution_mode"))?),
        actions,
        checks: planned_checks(args)?,
    }))
}

fn subjects(
    value: Option<&Value>,
) -> Result<Vec<butler_turn::btcc::PlanSubject>, WorkArgumentError> {
    value
        .cloned()
        .map(serde_json::from_value)
        .transpose()
        .map_err(|e| WorkArgumentError::Required(format!("valid subjects: {e}")))
        .map(Option::unwrap_or_default)
}
