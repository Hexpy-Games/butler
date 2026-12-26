//! Task drafts: private to this Butler, never in canon, an event or an online project.
use super::super::*;
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use serde_json::json;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Body {
    title: String,
    description: String,
    plan_id: Option<String>,
    assignee: Option<String>,
    tags: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Save {
    id: Option<String>,
    revision: Option<i64>,
    kept: bool,
    body: Body,
}

const SELECT: &str = "SELECT id,revision,kept,updated_at,body FROM app_canon_drafts";

pub(in crate::gateway::application) async fn list(
    app: &AppApplication,
    project: String,
) -> Result<Value, GatewayApplicationError> {
    app.storage
        .read(move |db| {
            if projects::rows::active_by_id(db, &project)?.is_none() {
                return Ok(Err(project_not_found()));
            }
            let filter = "WHERE project_id=?1 ORDER BY updated_at DESC,id";
            let drafts = rows(db, filter, &project)?;
            Ok(Ok(json!({"drafts":drafts})))
        })
        .await
        .map_err(app_error)?
}

pub(in crate::gateway::application) async fn save(
    app: &AppApplication,
    project: String,
    input: Value,
) -> Result<Value, GatewayApplicationError> {
    let input: Save = serde_json::from_value(input)
        .map_err(|_| public(400, "invalid_draft", "Invalid draft."))?;
    let body =
        serde_json::to_string(&input.body).map_err(GatewayApplicationError::internal_from)?;
    let files = butler_canon::store::attachment_references_lenient(&input.body.description);
    let clock = app.dependencies.identity_clock.clone();
    let expires = clock.iso_after_millis(24 * 60 * 60 * 1000);
    app.storage
        .execute(move |db| {
            let tx = db.savepoint().map_err(AppStorageError::sqlite)?;
            if projects::rows::active_by_id(&tx, &project)?.is_none() {
                return Ok(Err(project_not_found()));
            }
            let now = clock.now_iso();
            let mut saved = None;
            if let (Some(id), Some(revision)) = (input.id, input.revision) {
                let changed = tx
                    .execute(
                        "UPDATE app_canon_drafts SET kept=?1,
                        updated_at=CASE WHEN body=?2 THEN updated_at ELSE ?3 END,
                        body=?2,revision=revision+1
                        WHERE id=?4 AND project_id=?5 AND (revision=?6 OR body=?2)",
                        params![input.kept, body, now, id, project, revision],
                    )
                    .map_err(AppStorageError::sqlite)?;
                saved = (changed > 0).then_some(id);
            }
            let id = match saved {
                Some(id) => id,
                None => {
                    // The draft was changed elsewhere or is gone; both texts are kept.
                    let id = format!("draft-{}", clock.new_uuid());
                    tx.execute(
                        "INSERT INTO app_canon_drafts VALUES(?1,?2,1,?3,?4,?5)",
                        params![id, project, input.kept, body, now],
                    )
                    .map_err(AppStorageError::sqlite)?;
                    id
                }
            };
            super::files::pin_dropped(&tx, &id, &files, &expires)?;
            super::files::reference(&tx, &id, &files)?;
            let row = rows(&tx, "WHERE id=?1", &id)?.pop().unwrap_or_default();
            tx.commit().map_err(AppStorageError::sqlite)?;
            Ok(Ok(row))
        })
        .await
        .map_err(app_error)?
}

pub(in crate::gateway::application) async fn delete(
    app: &AppApplication,
    project: String,
    id: String,
) -> Result<Value, GatewayApplicationError> {
    let draft = id.clone();
    app.storage
        .execute(move |db| {
            if projects::rows::active_by_id(db, &project)?.is_none() {
                return Ok(Err(project_not_found()));
            }
            db.execute(
                "DELETE FROM app_canon_drafts WHERE id=?1 AND project_id=?2",
                params![draft, project],
            )
            .map_err(AppStorageError::sqlite)?;
            Ok(Ok(()))
        })
        .await
        .map_err(app_error)??;
    let _files = app.canon_file_lifetimes.lock().await;
    super::files::sweep(app, false).await?;
    Ok(json!({"id":id}))
}

fn rows(db: &Connection, filter: &str, key: &str) -> Result<Vec<Value>, AppStorageError> {
    let mut stmt = db
        .prepare(&format!("{SELECT} {filter}"))
        .map_err(AppStorageError::sqlite)?;
    let mut drafts = stmt
        .query_map([key], |row| {
            let body: Value = serde_json::from_str(&row.get::<_, String>(4)?).map_err(|error| {
                rusqlite::Error::FromSqlConversionFailure(
                    4,
                    rusqlite::types::Type::Text,
                    Box::new(error),
                )
            })?;
            Ok(
                json!({"id":row.get::<_, String>(0)?,"revision":row.get::<_, i64>(1)?,
                "kept":row.get::<_, bool>(2)?,"updated_at":row.get::<_, String>(3)?,"body":body}),
            )
        })
        .map_err(AppStorageError::sqlite)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(AppStorageError::sqlite)?;
    for draft in &mut drafts {
        let attachments = super::files::list(db, draft["id"].as_str().unwrap_or_default())?;
        draft["attachments"] = attachments;
    }
    Ok(drafts)
}

fn project_not_found() -> GatewayApplicationError {
    public(404, "project_not_found", "Project not found.")
}
