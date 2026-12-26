//! App identities and attachments surround the independent canon transaction.
mod projects;
pub(super) use projects::recover;
mod read;
use super::*;
use crate::gateway::AppCanonDelegate;
pub(super) use read::language;
use serde_json::json;

pub(super) async fn execute(
    app: &AppApplication,
    action: &str,
    input: Value,
) -> Result<Value, GatewayApplicationError> {
    match action {
        "queue" | "queue_get" | "queue_edit" | "queue_hold" | "queue_take" => {
            super::canon_queue::execute(app, action, input).await
        }
        "get" => read::detail(app, field(&input, "id")?).await,
        "read" => read::canon_read(app, input).await,
        "propose" => propose(app, input).await,
        "resolve" => resolve(app, input).await,
        "outcome" => {
            let id = field(&input, "id")?;
            let row = app
                .dependencies
                .canon
                .proposal("raw".into(), json!({"id":id}))
                .await?;
            owned_by_delegate(app, &input, &row).await?;
            let change = &row["document"]["changes"][0];
            let applied = &row["document"]["result"]["applied"][0];
            let (spec_id, epic_id) = if change["op"] == "spec.create" {
                (&applied["id"], &change["id"])
            } else {
                (&change["id"], &Value::Null)
            };
            Ok(
                json!({"id":id,"spec_id":spec_id,"epic_id":epic_id,"summary":row["summary"],
                "state":row["state"],"revision":applied["revision"]}),
            )
        }
        _ => Err(public(400, "invalid_arguments", "Unknown canon operation.")),
    }
}
async fn propose(app: &AppApplication, input: Value) -> Result<Value, GatewayApplicationError> {
    let session = field(&input, "session_id")?;
    let owner = app.runtime_hint(&session).await?;
    let mut args = input["arguments"].clone();
    let summary = field(&args, "summary")?;
    let project = read::target_project(app, &session, args["project_id"].as_str()).await?;
    let mut changes = args["changes"]
        .as_array()
        .cloned()
        .ok_or_else(|| public(400, "invalid_arguments", "changes required"))?;
    for change in &mut changes {
        super::canon::refs::change(app, change).await?;
    }
    super::canon::git::resolve_proposed(app, project.as_deref(), &mut changes).await?;
    let files = app.canon_file_lifetimes.lock().await;
    read::attachments(app, &session, &mut changes).await?;
    let new_name = changes
        .iter()
        .find(|c| c["op"] == "project.create")
        .and_then(|c| c["name"].as_str())
        .map(str::to_owned);
    if let Some(name) = &new_name {
        super::projects::validate_branch_name(name)?;
    }
    let requires_confirmation = changes.iter().any(|change| change["op"] == "epic.delete");
    args["changes"] = json!(changes);
    args["new_name"] = json!(new_name);
    let id = app.dependencies.identity_clock.new_uuid();
    let result = app
        .dependencies
        .canon
        .proposal(
            "create".into(),
            json!({"id":id,"session_id":owner,
        "source_turn_id":input["turn_id"],"source_call_id":input["call_id"],"project_id":project,
        "summary":summary,"document":args,"created_at":app.dependencies.identity_clock.now_iso()}),
        )
        .await?;
    if input["apply"] == true
        && !requires_confirmation
        && result["ok"] == true
        && result["approval"].is_null()
    {
        drop(files);
        return resolve(app, json!({"id":id,"outcome":"accepted","by":null})).await;
    }
    Ok(result)
}
pub(super) async fn resolve(
    app: &AppApplication,
    input: Value,
) -> Result<Value, GatewayApplicationError> {
    let id = field(&input, "id")?;
    let _serial = app
        .canon_projection_locks
        .acquire(format!("proposal:{id}"))
        .await;
    let mut row = app
        .dependencies
        .canon
        .proposal("raw".into(), json!({"id":id}))
        .await?;
    owned_by_delegate(app, &input, &row).await?;
    if !input["delegate"].is_null() && row["awaits_app"] == 1 {
        return Err(public(403, "permission", "허용되지 않은 작업입니다."));
    }
    if input["by"] == "chat"
        && input["outcome"] == "accepted"
        && row["document"]["changes"]
            .as_array()
            .is_some_and(|changes| changes.iter().any(|change| change["op"] == "epic.delete"))
    {
        return Err(public(409, "approval_card_only", "Use the approval card."));
    }
    if let Some(session) = input["session_id"].as_str() {
        let owner = app.runtime_hint(session).await?;
        if row["session_id"] != owner {
            return Err(public(404, "ask_not_found", "Open proposal not found."));
        }
    }
    let by = input.get("by").cloned().unwrap_or(json!("card"));
    if let Some(result) = resolved(app, &id, &input, &row, &by).await? {
        return Ok(result);
    }
    if input.get("project_id").is_some() || input.get("new_name").is_some() {
        if let Some(name) = input["new_name"].as_str() {
            super::projects::validate_branch_name(name)?;
        }
        row = app
            .dependencies
            .canon
            .proposal(
                "select".into(),
                json!({"id":id,"project_id":input["project_id"],"new_name":input["new_name"]}),
            )
            .await?;
    }
    let _files = app.canon_file_lifetimes.lock().await;
    let project = projects::prepare(app, &id, &row, by.as_str()).await?;
    #[cfg(feature = "e2e-fixtures")]
    super::canon::hold(app, "canon_write").await?;
    let result = app
        .dependencies
        .canon
        .proposal(
            "apply".into(),
            json!({"id":id,"project_id":project,"by":by}),
        )
        .await;
    let applied = result.as_ref().is_ok_and(|r| r["ok"] == true);
    #[cfg(feature = "e2e-fixtures")]
    if applied {
        super::canon::hold(app, "canon_project_publish").await?;
    }
    projects::finish(app, &id, applied).await?;
    result
}
async fn owned_by_delegate(
    app: &AppApplication,
    input: &Value,
    row: &Value,
) -> Result<(), GatewayApplicationError> {
    if input["delegate"].is_null() {
        return Ok(());
    }
    let permission = || public(403, "permission", "허용되지 않은 작업입니다.");
    let delegate = AppCanonDelegate {
        name: input["delegate"]["name"]
            .as_str()
            .ok_or_else(permission)?
            .into(),
        title: input["delegate"]["title"]
            .as_str()
            .ok_or_else(permission)?
            .into(),
    };
    let admitted = app
        .dependencies
        .canon
        .admit(delegate.clone(), "canon.spec.propose".into())
        .await?;
    let actor: Value = serde_json::from_str(row["actor_json"].as_str().unwrap_or_default())
        .map_err(|_| permission())?;
    if admitted["allowed"] != true || row["source"] != "mcp" || actor["client"] != delegate.name {
        return Err(permission());
    }
    Ok(())
}
fn field(input: &Value, key: &str) -> Result<String, GatewayApplicationError> {
    input[key]
        .as_str()
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .ok_or_else(|| public(400, "invalid_arguments", &format!("{key} required")))
}
fn public(status: u16, code: &str, message: &str) -> GatewayApplicationError {
    GatewayApplicationError::Public {
        status,
        code: code.into(),
        message: message.into(),
        source: None,
    }
}

async fn resolved(
    app: &AppApplication,
    id: &str,
    input: &Value,
    row: &Value,
    by: &Value,
) -> Result<Option<Value>, GatewayApplicationError> {
    if matches!(
        input["outcome"].as_str(),
        Some("declined" | "dropped" | "dismiss")
    ) {
        let row = app
            .dependencies
            .canon
            .proposal("cancel".into(), json!({"id":id,"by":by}))
            .await?;
        return Ok(Some(
            json!({"ok":true,"ask_id":format!("canon:{id}"),"state":row["state"]}),
        ));
    }
    if input["outcome"] != "accepted" {
        return Err(public(400, "invalid_outcome", "Use accepted or declined."));
    }
    if row["state"] == "applied" {
        return Ok(Some(row["document"]["result"].clone()));
    }
    if row["state"] != "open" {
        return Err(public(
            409,
            "ask_not_open",
            "This proposal is no longer open.",
        ));
    }
    Ok(None)
}
