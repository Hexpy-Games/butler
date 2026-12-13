//! Source command result assembly after process, budgeting, and artifact publication.

use serde_json::Value;

use super::super::artifacts::{Artifact, SpaceRefused};
use super::super::{evidence, structured_stdout, validation};
use butler_core::json::JsonDocument;
use butler_platform::secure_fs::MAX_RESULT_TOTAL_BYTES;
use butler_runtime::context::BudgetedToolOutput;
use butler_turn::btcc::BtccError;
use butler_turn::workspace::GuidedSummary;

#[derive(Clone, Copy)]
pub(super) struct Assembly<'a> {
    pub base: &'a JsonDocument,
    pub budget: &'a BudgetedToolOutput,
    pub summary: &'a GuidedSummary,
    pub artifacts: &'a [Artifact],
    pub requested: usize,
    pub declared: usize,
    pub publication_error: Option<&'a SpaceRefused>,
    pub registered: bool,
    pub effect: Option<&'a str>,
    pub structured: Option<&'a structured_stdout::Metadata>,
    /// The folders a contained read could read besides the project.
    pub read_roots: &'a [std::path::PathBuf],
}

pub(super) fn assemble(input: Assembly<'_>) -> Result<JsonDocument, BtccError> {
    let Assembly {
        base,
        budget,
        summary,
        artifacts,
        requested,
        declared,
        registered,
        effect,
        structured,
        ..
    } = input;
    let success = budget.exit_code == Some(0) && !budget.timed_out;
    let mut encoded = String::from("{\"ok\":");
    encoded.push_str(if success { "true" } else { "false" });
    append_field_string(&mut encoded, "command", &summary.command)?;
    append_field_string(&mut encoded, "cwd", &summary.cwd)?;
    for key in [
        "exit_code",
        "timed_out",
        "stdout",
        "stderr",
        "output_presentation",
    ] {
        if let Some(value) = base
            .field(key)
            .map_err(|source| error("command_result_encoding_failed").with_source(source))?
        {
            append_raw(&mut encoded, key, value)?;
        }
    }
    append_sandbox(&mut encoded, input)?;
    if (success || registered) && requested > 0 {
        let unpublished = requested.saturating_sub(declared);
        let mut details = serde_json::json!({
            "ok": unpublished == 0 && input.publication_error.is_none(),
            "requested": requested,
            "published": declared,
            "unpublished": unpublished,
        });
        if unpublished > 0 || input.publication_error.is_some() {
            details["error"] = publication_failure(input.publication_error);
        }
        append_value(&mut encoded, "artifact_publication", &details)?;
    }
    if let Some(value) = base
        .field("butler_tool_artifact")
        .map_err(|source| error("command_result_encoding_failed").with_source(source))?
    {
        append_raw(&mut encoded, "butler_tool_artifact", value)?;
    }
    if !artifacts.is_empty() {
        if registered {
            append_raw(&mut encoded, "durable_artifact_created", "true")?;
            append_value(
                &mut encoded,
                "verified_output_files",
                &declared_files(artifacts, declared),
            )?;
            let labels: Vec<_> = artifacts
                .iter()
                .map(|artifact| artifact.path.as_str())
                .collect();
            let mut kinds = Vec::new();
            for artifact in artifacts {
                if !kinds.contains(&artifact.artifact_kind) {
                    kinds.push(artifact.artifact_kind);
                }
            }
            append_value(&mut encoded, "written_files", &serde_json::json!(labels))?;
            append_field_string(&mut encoded, "written_file", labels[0])?;
            append_value(&mut encoded, "artifact_labels", &serde_json::json!(labels))?;
            append_field_string(&mut encoded, "artifact_label", labels[0])?;
            append_value(&mut encoded, "artifact_kinds", &serde_json::json!(kinds))?;
            append_field_string(&mut encoded, "artifact_kind", kinds[0])?;
            if kinds
                .iter()
                .any(|kind| matches!(*kind, "csv_file" | "table_file"))
            {
                append_raw(&mut encoded, "data_table_created", "true")?;
            }
            if kinds.contains(&"chart_file") {
                append_raw(&mut encoded, "chart_rendered", "true")?;
            }
        } else {
            append_value(&mut encoded, "artifacts", &serde_json::json!(&artifacts))?;
            append_value(
                &mut encoded,
                "verified_output_files",
                &serde_json::json!(&artifacts),
            )?;
        }
    }
    if registered || !artifacts.is_empty() {
        append_value(
            &mut encoded,
            "evidence_receipts",
            &serde_json::json!(evidence::receipts(success, artifacts)),
        )?;
        let suppressed = budget
            .output_presentation
            .as_ref()
            .is_some_and(|p| p.suppressed);
        if registered {
            let receipts = validation::capability_receipts(
                budget.exit_code,
                budget.timed_out,
                suppressed,
                budget.butler_tool_artifact.is_some(),
                artifacts,
                structured.map_or(&[], |value| value.validations.as_slice()),
            )?;
            append_raw(&mut encoded, "evidence_capability_receipts", &receipts)?;
        } else {
            append_value(
                &mut encoded,
                "evidence_capability_receipts",
                &serde_json::json!(evidence::capability_receipts(
                    budget.exit_code,
                    budget.timed_out,
                    suppressed,
                    budget.butler_tool_artifact.is_some(),
                    artifacts
                )),
            )?;
        }
    }
    if let Some(effect) = effect {
        append_field_string(&mut encoded, "effect", effect)?;
        append_raw(&mut encoded, "command_outcome_observed", "true")?;
    }
    encoded.push('}');
    JsonDocument::from_encoded(encoded)
        .map_err(|source| error("command_result_encoding_failed").with_source(source))
}

fn publication_failure(error: Option<&SpaceRefused>) -> Value {
    if let Some(error) = error {
        serde_json::json!({
            "code": "deliver_space_full",
            "needed_bytes": error.needed,
            "available_bytes": MAX_RESULT_TOTAL_BYTES,
            "message": "The declared output files do not fit in the delivery space. None were delivered. Declare fewer or smaller files."
        })
    } else {
        serde_json::json!({
            "code": "declared_output_files_unavailable",
            "message": "Some declared output files could not be published. Declare existing regular files inside the active workspace or Butler artifact directory."
        })
    }
}

fn append_sandbox(encoded: &mut String, input: Assembly<'_>) -> Result<(), BtccError> {
    let Assembly {
        registered,
        effect,
        base,
        budget,
        summary,
        read_roots,
        ..
    } = input;
    if !summary.sandbox_violation.is_empty() {
        append_value(
            encoded,
            "sandbox_violation",
            &serde_json::json!(summary.sandbox_violation),
        )?;
    }
    let failed = budget.exit_code != Some(0) || budget.timed_out;
    append_denial(
        encoded,
        base,
        failed && !registered && effect.is_none(),
        read_roots,
    )?;
    append_field_string(
        encoded,
        "sandbox",
        if registered || effect.is_some() {
            "unisolated"
        } else {
            "read_only_contained"
        },
    )
}

/// A failed contained read: what it could reach and how to rerun.
fn append_denial(
    out: &mut String,
    base: &JsonDocument,
    failed_read: bool,
    read_roots: &[std::path::PathBuf],
) -> Result<(), BtccError> {
    if !failed_read {
        return Ok(());
    }
    if let Some(stderr) = base
        .field("stderr")
        .map_err(|source| error("command_result_encoding_failed").with_source(source))?
    {
        let stderr: String = serde_json::from_str(stderr)
            .map_err(|source| error("command_result_encoding_failed").with_source(source))?;
        if let Some((kind, _)) = butler_platform::command_sandbox::sandbox_denial(&stderr) {
            append_field_string(out, "sandbox_denial", kind)?;
        }
    }
    let read: Vec<_> = read_roots.iter().map(std::path::PathBuf::as_path).collect();
    let hint = butler_platform::command_sandbox::contained_failure(&[], &read);
    append_field_string(out, "next_step", &hint)
}

fn append_raw(out: &mut String, key: &str, value: &str) -> Result<(), BtccError> {
    out.push(',');
    butler_core::json::write_string(key, out)
        .map_err(|source| error("command_result_encoding_failed").with_source(source))?;
    out.push(':');
    out.push_str(value);
    Ok(())
}

fn append_field_string(out: &mut String, key: &str, value: &str) -> Result<(), BtccError> {
    out.push(',');
    butler_core::json::write_string(key, out)
        .map_err(|source| error("command_result_encoding_failed").with_source(source))?;
    out.push(':');
    butler_core::json::write_string(value, out)
        .map_err(|source| error("command_result_encoding_failed").with_source(source))
}

fn append_value(out: &mut String, key: &str, value: &Value) -> Result<(), BtccError> {
    let encoded = butler_core::json::stringify(value)
        .map_err(|source| error("command_result_encoding_failed").with_source(source))?;
    append_raw(out, key, &encoded)
}

fn error(code: &'static str) -> BtccError {
    BtccError::relayed(code, code)
}

fn declared_files(artifacts: &[Artifact], declared: usize) -> Value {
    serde_json::json!(
        artifacts
            .iter()
            .cloned()
            .enumerate()
            .map(|(index, mut file)| {
                file.deliverable = index < declared;
                file
            })
            .collect::<Vec<_>>()
    )
}
