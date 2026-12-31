use serde_json::{Value, json};

use crate::host::GuidedWorkTools;
use butler_core::json::JsonDocument;
use butler_core::tool_protocol::ToolName;
use butler_turn::btcc::{
    BtccError, GuidedInvocation, ModelRoundToolCall, ToolExecutionError, ToolJournalFinish,
    ToolJournalFinishStatus, ToolJournalRecord, ToolJournalStart,
};

use super::GuidedTools;
use super::occurrence::{Occurrence, occurrence};
use super::turn_guard::{holds_external, holds_outside, reads_external};

pub(super) async fn execute(
    owner: &GuidedTools,
    invocation: GuidedInvocation<'_>,
    call: &ModelRoundToolCall,
) -> Result<JsonDocument, ToolExecutionError> {
    let direct = super::discovery::by_name(owner, call);
    let call = direct.as_ref().unwrap_or(call);
    let timing = Some(super::super::command::timing::CommandTiming::new("handler"));
    let (effective_name, presentation_args, catalog_id) = super::discovery::effective(call);
    let (record, call_id) = restore_call(
        owner,
        call,
        (&effective_name, &presentation_args, catalog_id.as_deref()),
    )
    .await?;
    owner
        .activity
        .observe_tool(&owner.binding.turn_id, call, &call_id, invocation.progress)
        .await
        .map_err(ToolExecutionError::Integrity)?;
    let approval_mode = super::permission_mode::approved(owner, &call_id, &effective_name).await?;
    if approval_mode.is_none() && (!owner.visible(&call.name) || !owner.authorized(&call.name)) {
        return unavailable(
            owner,
            call,
            record.as_ref(),
            &call_id,
            &effective_name,
            &presentation_args,
            invocation
                .turn
                .context
                .pointer("/executionPolicy/role")
                .and_then(Value::as_str)
                .is_some_and(|role| role != "butler"),
        )
        .await;
    }
    if let Some(output) = replayed(
        owner,
        invocation,
        call,
        record.as_ref(),
        (&effective_name, &presentation_args),
    )
    .await?
    {
        return Ok(output);
    }
    if record.is_none() {
        start(owner, call, &call_id, &effective_name, &presentation_args).await?;
    }
    refuse_stopped(owner, invocation, &call_id).await?;
    if let Some(timing) = &timing {
        timing.mark("before_dispatch");
    }
    let result = super::permission_mode::with_approval(
        approval_mode,
        effective_name.clone(),
        super::task_writes::dispatch(owner, invocation, call, &call_id, &effective_name),
    )
    .await;
    let result = cancel_if_stopped(owner, &call_id, result).await?;
    if let Some(timing) = &timing {
        timing.mark("result_returned");
    }
    observe(owner, call, (&effective_name, &presentation_args), &result).await?;
    if result.field("authority_pending").ok().flatten() == Some("true") {
        // Authority admission atomically moved this call to awaiting_authority.
        // The loop persists the pending result in its continuation, not as a
        // completed tool-journal result before a decision exists.
        return Ok(result);
    }
    let external = reads_external(&effective_name, &presentation_args)
        || holds_outside(&result)
        || holds_external(&result);
    complete(owner, invocation, call, call_id, (result, external)).await
}

/// The last step before dispatch: after a stop accepted while the call was
/// prepared, the tool never starts.
pub(super) async fn refuse_stopped(
    owner: &GuidedTools,
    invocation: GuidedInvocation<'_>,
    call_id: &str,
) -> Result<(), ToolExecutionError> {
    #[cfg(feature = "e2e-fixtures")]
    butler_turn::btcc::pause_for_test("tool_start", &owner.binding.turn_id).await;
    if !invocation.cancellation.is_cancelled() {
        return Ok(());
    }
    let status = ToolJournalFinishStatus::Cancelled;
    finish(owner, call_id, status, None, false).await?;
    Err(integrity("turn_cancelled"))
}

/// A dispatch cut by a stop, as by one of its own nested steps, leaves its
/// call cancelled, as `complete` does.
async fn cancel_if_stopped(
    owner: &GuidedTools,
    call_id: &str,
    result: Result<JsonDocument, ToolExecutionError>,
) -> Result<JsonDocument, ToolExecutionError> {
    if matches!(&result, Err(ToolExecutionError::Integrity(error)) if error.code() == "turn_cancelled")
    {
        // A no-op on a row the dispatch already cancelled.
        finish(
            owner,
            call_id,
            ToolJournalFinishStatus::Cancelled,
            None,
            false,
        )
        .await?;
    }
    result
}

/// Resolve the durable occurrence and claim its original suspended call exactly once.
async fn restore_call(
    owner: &GuidedTools,
    call: &ModelRoundToolCall,
    (effective_name, presentation_args, catalog_id): (&str, &Value, Option<&str>),
) -> Result<(Option<ToolJournalRecord>, String), ToolExecutionError> {
    let index = next_index(owner);
    let occurrence = occurrence(&owner.binding.turn_id, index, call)
        .map_err(|error| ToolExecutionError::Integrity(error.contract()))?;
    let mut record = resolve_record(owner, &occurrence).await?;
    let mut call_id = record.as_ref().map_or_else(
        || occurrence.call_id.clone(),
        |record| record.call_id.clone(),
    );
    let resume = owner
        .resume_pool()
        .await
        .map_err(ToolExecutionError::Integrity)?;
    if record.is_some() {
        resume.lock().discard(&call_id);
    } else if occurrence.permits_signature_resume(&call.name) {
        let claimed = resume
            .lock()
            .claim(effective_name, presentation_args, catalog_id)
            .map_err(ToolExecutionError::Integrity)?;
        if let Some(claimed) = claimed {
            record = owner
                .journal
                .find_for_turn(owner.binding.turn_id.clone(), claimed.clone())
                .await
                .map_err(|error| ToolExecutionError::Integrity(error.into()))?;
            if record.is_none() {
                return Err(integrity("guided_tool_resume_record_missing"));
            }
            call_id = claimed;
        }
    }
    remember_provider(owner, &occurrence, &call_id);
    Ok((record, call_id))
}

async fn replayed(
    owner: &GuidedTools,
    invocation: GuidedInvocation<'_>,
    call: &ModelRoundToolCall,
    record: Option<&ToolJournalRecord>,
    (effective_name, presentation_args): (&str, &Value),
) -> Result<Option<JsonDocument>, ToolExecutionError> {
    let Some(record) = record else {
        return Ok(None);
    };
    match record.status.as_str() {
        "completed" => {
            let output = record_output(record)?;
            observe(owner, call, (effective_name, presentation_args), &output).await?;
            if GuidedWorkTools::repairs_completed_relation(&call.name)
                && output.field("ok").ok().flatten() == Some("true")
            {
                let repaired = super::dispatch::execute_work(owner, call, &record.call_id).await?;
                if repaired.get("ok") != Some(&Value::Bool(true)) {
                    return Err(integrity("guided_work_relation_repair_failed"));
                }
            }
            super::dispatch::publish_work_result(
                owner,
                invocation,
                &call.name,
                &record.call_id,
                &output,
            )
            .await?;
            Ok(Some(output))
        }
        "failed" | "cancelled" => prior_failure(&call.name, &record.status).map(Some),
        "started" | "awaiting_authority"
            if interrupted_call(call, effective_name, &record.status) =>
        {
            uncertain_mutation(effective_name).map(Some)
        }
        _ => Ok(None),
    }
}

async fn unavailable(
    owner: &GuidedTools,
    call: &ModelRoundToolCall,
    record: Option<&ToolJournalRecord>,
    call_id: &str,
    effective_name: &str,
    presentation_args: &Value,
    delegated: bool,
) -> Result<JsonDocument, ToolExecutionError> {
    let hint = if delegated {
        format!(" {}", butler_turn::btcc::CAPABILITY_HANDOFF_HINT)
    } else {
        String::new()
    };
    let denied = json!({"ok":false,"error":{"code":"tool_not_authorized",
            "message":format!("{} is not available for this Turn. Use an available tool or continue with known facts.{hint}",call.name)}});
    let denied = encoded(&denied)?;
    if record.is_none() {
        start(owner, call, call_id, effective_name, presentation_args).await?;
        finish(
            owner,
            call_id,
            ToolJournalFinishStatus::Completed,
            Some(&denied),
            false,
        )
        .await?;
    }
    match record.filter(|record| record.result.is_some()) {
        Some(record) => record_output(record),
        None => Ok(denied),
    }
}

/// What a result (fresh or replayed) tells the turn: described catalog ids,
/// whether it brought in external content (D5), and where the browser went
/// (R5 provenance).
async fn observe(
    owner: &GuidedTools,
    call: &ModelRoundToolCall,
    (effective_name, args): (&str, &Value),
    output: &JsonDocument,
) -> Result<(), ToolExecutionError> {
    owner.observe_result(effective_name, args);
    if holds_outside(output) {
        owner.mark_opened().await;
    }
    if holds_external(output) {
        owner.mark_external();
        owner.hand_in_returned_child(output).await;
    }
    super::browser::discover_reached(owner, effective_name, output);
    super::discovery::remember_described(owner, call, output)
}

async fn complete(
    owner: &GuidedTools,
    invocation: GuidedInvocation<'_>,
    call: &ModelRoundToolCall,
    call_id: String,
    (result, external_content): (JsonDocument, bool),
) -> Result<JsonDocument, ToolExecutionError> {
    if invocation.cancellation.is_cancelled() {
        finish(
            owner,
            &call_id,
            ToolJournalFinishStatus::Cancelled,
            None,
            false,
        )
        .await?;
        return Err(integrity("turn_cancelled"));
    }
    finish(
        owner,
        &call_id,
        ToolJournalFinishStatus::Completed,
        Some(&result),
        external_content,
    )
    .await?;
    super::dispatch::publish_work_result(owner, invocation, &call.name, &call_id, &result).await?;
    Ok(result)
}

pub(super) async fn dispatch_result(
    owner: &GuidedTools,
    invocation: GuidedInvocation<'_>,
    call: &ModelRoundToolCall,
    call_id: &str,
) -> Result<JsonDocument, ToolExecutionError> {
    #[cfg(feature = "e2e-fixtures")]
    hold_stub_tool(owner, call).await?;
    #[cfg(feature = "e2e-fixtures")]
    if std::env::var("BUTLER_E2E_TIER").as_deref() == Ok("stub")
        && std::env::var("BUTLER_E2E_INTERRUPT_TOOL").as_deref() == Ok(call.name.as_str())
        && tokio::fs::remove_file(owner.binding.butler_data.join("e2e-interrupt-tool"))
            .await
            .is_ok()
    {
        butler_core::diagnostic!(
            "[native-tool] interrupted turn_id={} session_id={} capability={} code=e2e_tool_integrity_failure Injected tool integrity failure.",
            owner.binding.turn_id,
            owner.binding.source_session_id,
            call.name
        );
        return Err(integrity("e2e_tool_integrity_failure"));
    }
    match Box::pin(super::question::route(owner, invocation, call, call_id)).await {
        Ok(result) => Ok(result),
        Err(ToolExecutionError::Integrity(error)) if super::feedback::solvable(error.code()) => {
            super::feedback::contextual_result(owner, &error).await
        }
        Err(ToolExecutionError::Integrity(error)) => {
            butler_core::diagnostic!(
                "[native-tool] interrupted turn_id={} session_id={} capability={} code={} Tool execution could not safely continue.",
                owner.binding.turn_id,
                owner.binding.source_session_id,
                call.name,
                error.code()
            );
            Err(ToolExecutionError::Integrity(error))
        }
    }
}

#[cfg(feature = "e2e-fixtures")]
async fn hold_stub_tool(
    owner: &GuidedTools,
    call: &ModelRoundToolCall,
) -> Result<(), ToolExecutionError> {
    if std::env::var("BUTLER_E2E_TIER").as_deref() != Ok("stub")
        || std::env::var("BUTLER_E2E_HOLD_TOOL").as_deref() != Ok(call.name.as_str())
    {
        return Ok(());
    }
    let hold = owner.binding.butler_data.join("e2e-hold-tool");
    if !tokio::fs::try_exists(&hold)
        .await
        .map_err(|_| integrity("e2e_tool_hold_failed"))?
    {
        return Ok(());
    }
    let marker = owner.binding.butler_data.join("e2e-held-tool");
    let call_id = call.id.clone();
    // Existence is the waiter's signal, so publish only the complete tool ID.
    tokio::task::spawn_blocking(move || {
        butler_platform::secure_fs::replace_private(
            &marker,
            |file| std::io::Write::write_all(file, call_id.as_bytes()),
            std::convert::identity,
        )
    })
    .await
    .map_err(|_| integrity("e2e_tool_hold_failed"))?
    .map_err(|_| integrity("e2e_tool_hold_failed"))?;
    while tokio::fs::try_exists(&hold)
        .await
        .map_err(|_| integrity("e2e_tool_hold_failed"))?
    {
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    Ok(())
}

pub(super) fn next_index(owner: &GuidedTools) -> u64 {
    let mut state = owner.state.lock();
    let current = state.next_call_index;
    state.next_call_index += 1;
    current
}
pub(super) fn remember_provider(owner: &GuidedTools, occurrence: &Occurrence, call_id: &str) {
    if let Some(provider) = &occurrence.provider_call_id {
        owner
            .state
            .lock()
            .journal_by_provider
            .insert(provider.clone(), call_id.into());
    }
}
async fn resolve_record(
    owner: &GuidedTools,
    occurrence: &Occurrence,
) -> Result<Option<ToolJournalRecord>, ToolExecutionError> {
    if let Some(record) = owner
        .journal
        .find_for_turn(owner.binding.turn_id.clone(), occurrence.call_id.clone())
        .await
        .map_err(|error| ToolExecutionError::Integrity(error.into()))?
    {
        return Ok(Some(record));
    }
    if let Some(legacy) = &occurrence.legacy_call_id {
        return owner
            .journal
            .find_for_turn(owner.binding.turn_id.clone(), legacy.clone())
            .await
            .map_err(|error| ToolExecutionError::Integrity(error.into()));
    }
    Ok(None)
}
pub(super) async fn start(
    owner: &GuidedTools,
    call: &ModelRoundToolCall,
    call_id: &str,
    effective_name: &str,
    presentation_args: &Value,
) -> Result<(), ToolExecutionError> {
    owner
        .journal
        .start(ToolJournalStart {
            turn_id: owner.binding.turn_id.clone(),
            call_id: call_id.into(),
            tool_name: effective_name.into(),
            raw_arguments: call.raw_arguments.clone(),
            arguments: presentation_args.clone(),
        })
        .await
        .map_err(|error| ToolExecutionError::Integrity(error.into()))
}
pub(super) async fn finish(
    owner: &GuidedTools,
    call_id: &str,
    status: ToolJournalFinishStatus,
    result: Option<&JsonDocument>,
    external_content: bool,
) -> Result<(), ToolExecutionError> {
    owner
        .journal
        .finish(ToolJournalFinish {
            call_id: call_id.into(),
            status,
            result: result.cloned(),
            changed_files: None,
            error_code: matches!(status, ToolJournalFinishStatus::Cancelled)
                .then(|| "cancelled".into()),
            external_content,
            opened_outside: result.is_some_and(holds_outside),
        })
        .await
        .map_err(|error| ToolExecutionError::Integrity(error.into()))
}
fn record_output(record: &ToolJournalRecord) -> Result<JsonDocument, ToolExecutionError> {
    record
        .result
        .clone()
        .ok_or_else(|| integrity("guided_tool_record_result_missing"))
}
fn prior_failure(name: &str, status: &str) -> Result<JsonDocument, ToolExecutionError> {
    let code = if status == "cancelled" {
        "prior_tool_call_cancelled"
    } else {
        "prior_tool_call_failed"
    };
    JsonDocument::from_value(&json!({"ok":false,"error":{"code":code,"message":format!(
        "The previous {name} call did not complete successfully. Adjust the call or continue with other evidence."
    )}})).map_err(|_| integrity("guided_tool_result_invalid"))
}
pub(super) fn uncertain_mutation(name: &str) -> Result<JsonDocument, ToolExecutionError> {
    JsonDocument::from_value(&json!({"ok":false,"error":{"code":"prior_mutation_completion_unknown",
        "message":format!("A previous {name} call may have changed external state, but its result was not durably recorded. Inspect the target before deciding whether another mutation is safe.")}}))
    .map_err(|_| integrity("guided_tool_result_invalid"))
}
fn encoded(value: &Value) -> Result<JsonDocument, ToolExecutionError> {
    JsonDocument::from_value(value)
        .map_err(|error| integrity_message("guided_tool_result_json", error.to_string()))
}
fn integrity(code: &'static str) -> ToolExecutionError {
    ToolExecutionError::Integrity(BtccError::relayed(code, code))
}
fn integrity_message(code: &'static str, message: String) -> ToolExecutionError {
    ToolExecutionError::Integrity(BtccError::relayed(code, message))
}

fn interrupted_call(call: &ModelRoundToolCall, effective_name: &str, status: &str) -> bool {
    status == "started" && super::image_gen::supports(effective_name)
        || !GuidedTools::supports(&call.name)
        || matches!(
            ToolName::parse(effective_name),
            Some(ToolName::UpdateOnboardingProfile | ToolName::IngestTaskMemory)
        )
}
