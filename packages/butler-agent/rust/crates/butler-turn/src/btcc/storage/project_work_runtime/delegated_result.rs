//! Validate runtime settlement against committed delegation/result authority.
use super::super::{StorageError, StorageResult, subsessions, work};
use crate::btcc::{
    DispositionCommand, DispositionStatus, ProjectWorkDispositionPreparation, StorageCode, WorkView,
};
use rusqlite::{Connection, OptionalExtension, params};

/// Delegated-result summaries in the Ledger stay within its 4096 UTF-16 unit limit.
pub(crate) fn ledger_summary(text: &str) -> &str {
    let mut units = 0;
    for (index, character) in text.char_indices() {
        units += character.len_utf16();
        if units > 4096 {
            return &text[..index];
        }
    }
    text
}

pub(super) fn prepare(
    db: &Connection,
    command: &DispositionCommand,
    current: &WorkView,
    result: &str,
) -> StorageResult<ProjectWorkDispositionPreparation> {
    let row: Option<(String, String, String, String)> = db.query_row(
        "SELECT x.status,x.summary,x.acceptance_evidence_json,x.relation_id FROM btcc_steward_results x JOIN btcc_subsession_delegations d USING(relation_id) JOIN btcc_session_relations r USING(relation_id) WHERE x.result_id=?1 AND r.parent_session_id=?2 AND x.child_turn_id=?3 AND json_extract(d.packet_json,'$.child_role')='steward' AND json_extract(d.packet_json,'$.parent_work_ref.work_id')=?4",
        params![result, command.input.scope.session_id, command.input.scope.turn_id, current.work_id],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
    ).optional().map_err(StorageError::sqlite)?;
    let invalid = || {
        StorageError::new(
            StorageCode::ProjectWorkProgressInvalid,
            "Delegated result does not authorize this disposition",
        )
    };
    let Some((status, summary, evidence, relation)) = row else {
        return Err(invalid());
    };
    let relation = subsessions::read(db, "r.relation_id=?1", &relation)?.ok_or_else(invalid)?;
    let parent = relation
        .packet
        .parent_work_ref
        .as_ref()
        .ok_or_else(invalid)?;
    let summary = ledger_summary(&summary).to_owned();
    let expected = match work::settled_status(db, &relation, &status)? {
        "success" | "completed" => DispositionStatus::Completed,
        "cancelled" | "abandoned" => DispositionStatus::Open,
        _ => DispositionStatus::Blocked,
    };
    let evidence: Vec<String> = serde_json::from_str(&evidence).map_err(|_| invalid())?;
    if command.input.work_id != current.work_id
        || command.input.disposition != expected
        || command.normalized_summary != butler_core::public_text::trim_js_whitespace(&summary)
        || command.evidence_refs != evidence
        || current
            .current_plan
            .as_ref()
            .is_none_or(|p| p.plan_revision_id != parent.plan_revision_id)
    {
        return Err(invalid());
    }
    let status = match expected {
        DispositionStatus::Completed => crate::btcc::ActionStatus::Done,
        DispositionStatus::Open => crate::btcc::ActionStatus::Skipped,
        DispositionStatus::Blocked => crate::btcc::ActionStatus::Blocked,
    };
    let action_progress = current
        .action_progress
        .iter()
        .map(|action| crate::btcc::ActionProgress {
            action_key: action.action_key.clone(),
            status,
            note: Some(summary.clone()),
        })
        .collect();
    Ok(ProjectWorkDispositionPreparation::Apply {
        action_progress,
        evidence_snapshot: evidence,
    })
}
