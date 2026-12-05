use super::{
    AppMemoryCommand, Arc, Body, HttpError, HttpState, Method, Response, StatusCode, execute,
    read_body_with_limit,
};

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Delete {
    scope: String,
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
        .filter(|id| !id.is_empty() && !id.contains('/') && request.method() == Method::DELETE)
        .ok_or_else(|| HttpError::public(404, "not_found", "Route not found."))?;
    let bytes = read_body_with_limit(request.into_body(), 16_384).await?;
    let input: Delete = serde_json::from_slice(&bytes)
        .map_err(|_| HttpError::public(400, "invalid_request", "Invalid memory request."))?;
    Ok(AppMemoryCommand::DeleteLesson {
        scope: input.scope,
        id: id.into(),
    })
}
