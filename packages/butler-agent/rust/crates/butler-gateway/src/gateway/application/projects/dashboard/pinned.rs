//! The pinned materials alone, in pin order.

use std::collections::HashMap;

use serde_json::{Value, json};

use super::super::{AppApplication, GatewayApplicationError, app_error};
use super::artifacts::{DashboardArtifact, artifact_document, read_artifact};
use super::library_items;
use super::materials::MaterialRow;
use super::project::{DashboardProject, pins};

pub(super) async fn get(
    application: &AppApplication,
    project: &DashboardProject,
) -> Result<Value, GatewayApplicationError> {
    let pinned = pin_refs(project)?;
    let artifacts = read_pinned_artifacts(application, &project.id, &pinned).await?;
    let from_ledger = |kind: &str| !matches!(kind, "library" | "artifact");
    let ledger_pinned = pinned.iter().any(|(kind, _, _)| from_ledger(kind));
    let ledger = match &project.ledger_project_id {
        Some(ledger_id) if ledger_pinned => application
            .dependencies
            .project_dashboard_ledger
            .snapshot(project.id.clone(), ledger_id.clone())
            .await
            .map(Some),
        _ => Ok(None),
    };
    // A failed read hides the ledger's pins; it does not say they are gone.
    let unread = ledger.is_err();
    let ledger = ledger.unwrap_or_default();
    let mut documents = Vec::with_capacity(pinned.len());
    for (kind, id, revision) in &pinned {
        if unread && from_ledger(kind) {
            continue;
        }
        let document = match kind.as_str() {
            "library" => library_items::read(application, &project.id, id)
                .await?
                .map(|item| library_items::document(&project.id, &item)),
            "artifact" => artifacts.get(id).map(artifact_document),
            _ => ledger.as_ref().and_then(|snapshot| {
                snapshot
                    .records
                    .iter()
                    .find(|record| record.kind == *kind && record.id == *id)
                    .map(|record| {
                        MaterialRow::from_record(record, &snapshot.revision).document(&project.id)
                    })
            }),
        };
        documents.push(
            document
                .unwrap_or_else(|| MaterialRow::missing(kind, id, revision).document(&project.id)),
        );
    }
    Ok(json!({
        "status":if unread { "source_unavailable" } else { "ready" },
        "total":documents.len(),
        "nextCursor":null,
        "documents":documents,
    }))
}

/// The complete `(kind, id, revision)` pins of a project, in pin order.
pub(super) fn pin_refs(
    project: &DashboardProject,
) -> Result<Vec<(String, String, String)>, GatewayApplicationError> {
    Ok(pins(project)
        .map_err(app_error)?
        .iter()
        .filter_map(|pin| {
            let text = |key: &str| pin.get(key).and_then(Value::as_str).map(str::to_owned);
            Some((text("kind")?, text("id")?, text("revision")?))
        })
        .collect())
}

pub(super) async fn read_pinned_artifacts(
    application: &AppApplication,
    project_id: &str,
    pins: &[(String, String, String)],
) -> Result<HashMap<String, DashboardArtifact>, GatewayApplicationError> {
    let artifacts = pins
        .iter()
        .filter(|(kind, _, _)| kind == "artifact")
        .map(|(_, id, _)| id.clone())
        .collect::<Vec<_>>();
    let mut result = HashMap::new();
    for id in artifacts {
        let key = project_id.to_owned();
        let source_id = id.clone();
        let artifact = application
            .storage
            .read(move |db| read_artifact(db, &key, &source_id))
            .await
            .map_err(app_error)?;
        if let Some(artifact) = artifact
            && pins.iter().any(|(kind, pin_id, revision)| {
                kind == "artifact" && pin_id == &id && revision == &artifact.revision
            })
        {
            result.insert(id, artifact);
        }
    }
    Ok(result)
}
