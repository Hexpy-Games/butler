//! App-authored public materials and delivered-message artifact pages.

use std::collections::{HashMap, HashSet};

use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::super::{AppApplication, GatewayApplicationError};
use super::artifacts::DashboardArtifact;
use super::contracts::{
    AppProjectDashboardLedgerRecord, AppProjectDashboardPageQuery, invalid_request, source_changed,
    unavailable,
};
use super::cursor::{self, RevisionOffsetCursor};
use super::pinned::{pin_refs, read_pinned_artifacts};
use super::project::read_project;
use butler_core::public_text::sanitize_public_text;

pub(super) async fn get(
    application: &AppApplication,
    project_id: &str,
    query: AppProjectDashboardPageQuery,
) -> Result<Value, GatewayApplicationError> {
    if !(1..=100).contains(&query.limit) {
        return Err(invalid_request());
    }
    let project = read_project(application, project_id).await?;
    if query.pinned {
        return super::pinned::get(application, &project).await;
    }
    let Some(ledger_id) = project.ledger_project_id.clone() else {
        return Ok(unavailable("unbound"));
    };
    let Ok(snapshot) = application
        .dependencies
        .project_dashboard_ledger
        .snapshot(project.id.clone(), ledger_id)
        .await
    else {
        return Ok(unavailable("source_unavailable"));
    };
    let mut pinned = pin_refs(&project)?;
    pinned.retain(|(kind, _, _)| kind != "library");
    let mut kinds: HashSet<&str> = if query.all {
        ["spec", "plan", "report", "work", "task", "artifact"]
            .into_iter()
            .collect()
    } else {
        ["spec", "plan", "report", "artifact"].into_iter().collect()
    };
    if !query.all {
        kinds.extend(pinned.iter().map(|(kind, _, _)| kind.as_str()));
    }
    let artifacts = read_pinned_artifacts(application, &project.id, &pinned).await?;
    let pin_order = pinned
        .iter()
        .enumerate()
        .map(|(index, (kind, id, _))| (format!("{kind}:{id}"), index))
        .collect::<HashMap<_, _>>();
    let current_plans = snapshot
        .works
        .iter()
        .filter_map(|work| {
            work.managed
                .as_ref()
                .and_then(|managed| managed.current_plan.as_ref())
                .map(|plan| (work.record.id.clone(), plan.id.clone()))
        })
        .collect::<HashMap<_, _>>();
    let mut rows = snapshot
        .records
        .iter()
        .filter(|record| {
            kinds.contains(record.kind.as_str())
                && !(record.kind == "plan"
                    && !pin_order.contains_key(&format!("plan:{}", record.id))
                    && current_plans
                        .get(record.parent_id.as_deref().unwrap_or_default())
                        .is_some_and(|current| current != &record.id))
        })
        .map(|record| MaterialRow::from_record(record, &snapshot.revision))
        .collect::<Vec<_>>();
    rows.extend(artifacts.iter().map(|(id, artifact)| MaterialRow {
        id: id.clone(),
        kind: "artifact".into(),
        title: artifact.file.safe_name.clone(),
        path: artifact.file.safe_name.clone(),
        updated_at: artifact.file.created_at.clone(),
        status: "published".into(),
        unavailable: false,
        revision: artifact.revision.clone(),
        artifact: Some(artifact_json(artifact)),
    }));
    for (kind, id, revision) in &pinned {
        if !kinds.contains(kind.as_str())
            || artifacts.contains_key(id)
            || snapshot
                .records
                .iter()
                .any(|record| record.kind == *kind && record.id == *id)
        {
            continue;
        }
        rows.push(MaterialRow::missing(kind, id, revision));
    }
    rows.sort_by(|a, b| {
        pin_order
            .get(&format!("{}:{}", a.kind, a.id))
            .copied()
            .unwrap_or(usize::MAX)
            .cmp(
                &pin_order
                    .get(&format!("{}:{}", b.kind, b.id))
                    .copied()
                    .unwrap_or(usize::MAX),
            )
            .then_with(|| b.updated_at.cmp(&a.updated_at))
            .then_with(|| a.id.cmp(&b.id))
    });
    let artifact_digest = digest(
        &serde_json::to_vec(&artifacts.values().map(artifact_json).collect::<Vec<_>>())
            .unwrap_or_default(),
    );
    let page_revision = format!(
        "{}:{}:{}:{}",
        snapshot.revision, project.preferences_revision, query.all, artifact_digest
    );
    let offset = match query.cursor.as_deref() {
        Some(encoded) => {
            let cursor: RevisionOffsetCursor = cursor::decode(encoded)?;
            if cursor.revision != page_revision {
                return Err(source_changed("Reload the materials."));
            }
            cursor.offset.min(rows.len())
        }
        None => 0,
    };
    let total = rows.len();
    let selected = rows
        .iter()
        .skip(offset)
        .take(query.limit)
        .collect::<Vec<_>>();
    let next_cursor = (offset + selected.len() < total)
        .then(|| {
            cursor::encode(&RevisionOffsetCursor {
                revision: page_revision,
                offset: offset + selected.len(),
            })
            .ok()
        })
        .flatten();
    Ok(json!({
        "status":"ready",
        "total":total,
        "nextCursor":next_cursor,
        "documents":selected.iter().map(|row| row.document(&project.id)).collect::<Vec<_>>(),
    }))
}

#[derive(Clone)]
pub(super) struct MaterialRow {
    id: String,
    kind: String,
    title: String,
    path: String,
    updated_at: String,
    status: String,
    unavailable: bool,
    revision: String,
    artifact: Option<Value>,
}

impl MaterialRow {
    pub(super) fn from_record(record: &AppProjectDashboardLedgerRecord, revision: &str) -> Self {
        Self {
            id: record.id.clone(),
            kind: record.kind.clone(),
            title: record.title.clone(),
            path: record.path.clone(),
            updated_at: record.updated_at.clone(),
            status: record.status.clone(),
            unavailable: record.unavailable,
            revision: revision.to_owned(),
            artifact: None,
        }
    }

    /// A pin whose source is gone.
    pub(super) fn missing(kind: &str, id: &str, revision: &str) -> Self {
        Self {
            id: id.to_owned(),
            kind: kind.to_owned(),
            title: String::new(),
            path: String::new(),
            updated_at: String::new(),
            status: "unavailable".into(),
            unavailable: true,
            revision: revision.to_owned(),
            artifact: None,
        }
    }

    pub(super) fn document(&self, project_id: &str) -> Value {
        json!({
            "id":self.id,
            "project_id":project_id,
            "revision":self.revision,
            "kind":match self.kind.as_str() {"spec" => "spec", "report" => "report", _ => "plan"},
            "document_type":self.kind,
            "title":sanitize_public_text(&self.title, ""),
            "status":self.status,
            "safe_path_label":sanitize_public_text(&self.path, ""),
            "markdown":"",
            "updated_at":self.updated_at,
            "unavailable":self.unavailable,
            "artifact":self.artifact,
        })
    }
}

fn artifact_json(artifact: &DashboardArtifact) -> Value {
    let file = &artifact.file;
    json!({
        "id":artifact.id,
        "session_id":artifact.session_id,
        "project_id":artifact.project_id,
        "message_id":artifact.message_id,
        "turn_id":artifact.turn_id,
        "file_id":file.file_id,
        "title":sanitize_public_text(&file.safe_name, ""),
        "revision":artifact.revision,
        "mime_type":file.mime_type,
        "safe_path_label":sanitize_public_text(&file.safe_name, ""),
        "created_at":file.created_at,
    })
}

fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
