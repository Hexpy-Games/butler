//! Delivery of task-report and explicit-rule queue notices to the active graph.

use super::{Input, SyncRequest, SyncSource, dead_letter, error};
use crate::cognition::CognitionCode;
use crate::cognition::{
    ConsumeTypedLifecycleInput, MemoryGenerationTarget, RegisterTypedSourceInput,
    resolve_active_generation,
    sources::{
        TypedMemoryLifecycle, explicit_rule_bound, read_typed_memory_lifecycle, read_typed_record,
    },
};
use crate::lenient::Arg;

pub(super) async fn process(
    input: &Input,
    root: &std::path::Path,
    request: &SyncRequest,
    job_id: &str,
) -> crate::cognition::CognitionResult<bool> {
    match process_current(input, root, request.source(), job_id).await {
        Ok(processed) => Ok(processed),
        Err(_failure) if input.shutdown.is_cancelled() => Ok(false),
        Err(failure) => {
            dead_letter(input, root, request, failure.code(), &(input.clock)()).await?;
            Ok(false)
        }
    }
}

async fn process_current(
    input: &Input,
    root: &std::path::Path,
    source: &SyncSource,
    job_id: &str,
) -> crate::cognition::CognitionResult<bool> {
    let owned = input.clone();
    if super::super::blocking::run(move || {
        crate::cognition::reextract_preparing(&owned.data_root, &owned.environment).map_err(
            |error| {
                crate::cognition::CognitionError::new(
                    CognitionCode::MemoryGenerationUnavailable,
                    error.to_string(),
                )
                .with_source(error)
            },
        )
    })
    .await?
    {
        return Ok(false);
    }
    process_source(input, root, source, job_id).await
}

async fn process_source(
    input: &Input,
    root: &std::path::Path,
    source: &SyncSource,
    job_id: &str,
) -> crate::cognition::CognitionResult<bool> {
    let kind = match source.kind.valid().map(String::as_str) {
        Some("task_report") => "task_report",
        Some("explicit_record")
            if source.record_kind.valid().map(String::as_str) == Some("rule") =>
        {
            "explicit_record"
        }
        _ => return Err(error(CognitionCode::MemorySyncSourceUnavailable)),
    };
    let record_id = required(&source.record_id)?;
    let revision = required(&source.revision)?;
    let operation_id = required(&source.operation_id)?;
    let active = resolve_active_generation(&input.data_root, &input.environment)?;
    let memory_root = input.environment.memory_root(&input.data_root);
    let owner = read_typed_record(&input.data_root, &memory_root, kind, record_id)?;
    if owner
        .as_ref()
        .is_none_or(|owner| owner.revision != revision || owner.operation_id != operation_id)
    {
        let Some(disposition) = stale_disposition(
            input,
            &memory_root,
            [kind, record_id, operation_id, revision],
            owner.is_none(),
        )?
        else {
            return super::super::blocking::ack(root, job_id).await;
        };
        input
            .registration
            .consume_typed_lifecycle(ConsumeTypedLifecycleInput {
                data_root: input.data_root.clone(),
                expected_generation: active.generation_id,
                source_kind: kind.into(),
                record_id: record_id.into(),
                revision: revision.into(),
                operation_id: operation_id.into(),
                disposition,
                cancellation: input.shutdown.child_token(),
            })
            .await?;
        return super::super::blocking::ack(root, job_id).await;
    }
    let owner = owner.ok_or_else(|| error(CognitionCode::MemorySourceChanged))?;
    let progress = input
        .registration
        .register_typed_source(RegisterTypedSourceInput {
            data_root: input.data_root.clone(),
            target: MemoryGenerationTarget::Active {
                expected_generation: active.generation_id,
            },
            source_kind: kind.into(),
            record_id: record_id.into(),
            revision: revision.into(),
            operation_id: operation_id.into(),
            content_hash: owner.content_hash,
            completion_id: job_id.into(),
            cancellation: input.shutdown.child_token(),
        })
        .await?;
    if !progress.source.is_complete() {
        return Ok(false);
    }
    super::super::blocking::ack(root, job_id).await
}

/// How a notice that no longer matches its record retires it. `None` when
/// nothing is left of an instruction: there is nothing to register or retire,
/// and the notice must not hold up the queue.
fn stale_disposition(
    input: &Input,
    memory_root: &std::path::Path,
    [kind, record_id, operation_id, revision]: [&str; 4],
    record_gone: bool,
) -> crate::cognition::CognitionResult<Option<TypedMemoryLifecycle>> {
    match read_typed_memory_lifecycle(
        &input.data_root,
        memory_root,
        kind,
        record_id,
        operation_id,
        revision,
    )? {
        Some(TypedMemoryLifecycle::Forgotten) => Ok(Some(TypedMemoryLifecycle::Forgotten)),
        Some(TypedMemoryLifecycle::Superseded) => Ok(Some(TypedMemoryLifecycle::Superseded)),
        None if kind == "explicit_record"
            && record_gone
            && !explicit_rule_bound(memory_root, record_id)? =>
        {
            Ok(None)
        }
        Some(TypedMemoryLifecycle::Current) | None => {
            Err(error(CognitionCode::MemorySourceChanged))
        }
    }
}

fn required(field: &Arg<String>) -> crate::cognition::CognitionResult<&str> {
    field
        .valid()
        .map(String::as_str)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| error(CognitionCode::MemorySyncEntryInvalid))
}
