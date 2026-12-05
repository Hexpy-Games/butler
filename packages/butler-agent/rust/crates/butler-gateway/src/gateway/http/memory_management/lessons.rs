use super::{
    AppMemoryCommand, Arc, Body, HttpError, HttpState, Method, Response, StatusCode, execute,
    invalid, read_body_with_limit,
};
use crate::gateway::LessonChange;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Change {
    scope: String,
    op: String,
    #[serde(default)]
    when: Option<String>,
    #[serde(default, rename = "do")]
    action: Option<String>,
}

pub(super) async fn route(
    state: Arc<HttpState>,
    request: axum::http::Request<Body>,
    path: &str,
) -> Result<Response, HttpError> {
    let command = command(request, path).await?;
    execute(state, command, StatusCode::OK).await
}

async fn command(
    request: axum::http::Request<Body>,
    path: &str,
) -> Result<AppMemoryCommand, HttpError> {
    if request.method() == Method::GET {
        match path {
            "/memory/lessons" => return Ok(AppMemoryCommand::Lessons),
            "/memory/lessons/export" => return Ok(AppMemoryCommand::LessonsExport),
            _ => {}
        }
    }
    let id = path
        .strip_prefix("/memory/lessons/")
        .filter(|id| !id.is_empty() && !id.contains('/') && request.method() == Method::POST)
        .ok_or_else(|| HttpError::public(404, "not_found", "Route not found."))?;
    let bytes = read_body_with_limit(request.into_body(), 16_384).await?;
    let input: Change = serde_json::from_slice(&bytes).map_err(|_| invalid())?;
    let change = match input.op.as_str() {
        "edit" => LessonChange::Edit {
            when: input.when.ok_or_else(invalid)?,
            action: input.action.ok_or_else(invalid)?,
        },
        "retire" => LessonChange::Retire,
        "restore" => LessonChange::Restore,
        _ => return Err(invalid()),
    };
    Ok(AppMemoryCommand::ChangeLesson {
        scope: input.scope,
        id: id.into(),
        change,
    })
}
