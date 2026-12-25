//! Epic references people and outside tools write.
use super::*;

/// `{project id or name}/{number}` names an epic outside the app; the last slash splits, so a
/// project name may contain one.
pub(in crate::gateway::application) async fn epic_id(
    app: &AppApplication,
    value: &str,
) -> Result<String, GatewayApplicationError> {
    let reference = value
        .rsplit_once('/')
        .filter(|(project, number)| {
            !project.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit())
        })
        .and_then(|(project, number)| Some((project, number.parse::<i64>().ok()?)));
    let Some((project, number)) = reference else {
        return Ok(value.to_owned());
    };
    let project = delegated::resolve_project(app, project.to_owned()).await?;
    app.dependencies.canon.epic_by_number(project, number).await
}

pub(in crate::gateway::application) async fn replace(
    app: &AppApplication,
    value: &mut Value,
) -> Result<(), GatewayApplicationError> {
    if let Some(reference) = value.as_str() {
        let id = epic_id(app, reference).await?;
        *value = Value::String(id);
    }
    Ok(())
}

/// The epic references of an App or delegated request.
pub(super) async fn request(
    app: &AppApplication,
    request: &mut AppCanonRequest,
) -> Result<(), GatewayApplicationError> {
    use AppCanonResource::{
        Activity, Comment, CreateEpic, DeleteEpic, EditEpic, Epic, EpicProgress, ProposeNewSpec,
    };
    if matches!(
        request.resource,
        Epic | EpicProgress | EditEpic | DeleteEpic | Activity | Comment | ProposeNewSpec
    ) {
        request.id = epic_id(app, &request.id).await?;
    }
    if matches!(request.resource, CreateEpic | EditEpic)
        && let Some(before) = request.input.as_mut().and_then(|i| i.get_mut("before_id"))
    {
        replace(app, before).await?;
    }
    Ok(())
}

/// The epic references of one proposed change.
pub(in crate::gateway::application) async fn change(
    app: &AppApplication,
    change: &mut Value,
) -> Result<(), GatewayApplicationError> {
    if matches!(
        change["op"].as_str(),
        Some("epic.edit" | "epic.move" | "epic.delete" | "spec.create")
    ) && let Some(id) = change.get_mut("id")
    {
        replace(app, id).await?;
    }
    if let Some(before) = change.get_mut("before_id") {
        replace(app, before).await?;
    }
    if let Some(ids) = change.get_mut("work_ids").and_then(Value::as_array_mut) {
        for id in ids {
            replace(app, id).await?;
        }
    }
    Ok(())
}
