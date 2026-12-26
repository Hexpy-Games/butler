use super::router::Handler;
use super::*;

pub(super) const ROUTES: &[(&str, Handler)] = &[
    ("/projects/{id}/canon/drafts", Handler::CanonDrafts),
    (
        "/projects/{id}/canon/drafts/{draft_id}",
        Handler::CanonDrafts,
    ),
];
pub(super) async fn route(
    state: Arc<HttpState>,
    request: Request<Body>,
    uri: &Uri,
) -> Result<Response, HttpError> {
    if super::canon::delegate(request.headers())?.is_some() {
        return Err(HttpError::public(
            403,
            "permission",
            "허용되지 않은 작업입니다.",
        ));
    }
    let parts: Vec<_> = uri.path().trim_start_matches('/').split('/').collect();
    let app = &state.application;
    let data = match (request.method(), parts.as_slice()) {
        (&Method::GET, ["projects", id, "canon", "drafts"]) => {
            app.canon_drafts(subsessions::decode_component(id)?).await?
        }
        (&Method::POST, ["projects", id, "canon", "drafts"]) => {
            let id = subsessions::decode_component(id)?;
            let bytes = read_body_with_limit(request.into_body(), MAX_REQUEST_BODY_SIZE).await?;
            let input = serde_json::from_slice(&bytes).map_err(|_| HttpError::invalid_json())?;
            app.save_canon_draft(id, input).await?
        }
        (&Method::DELETE, ["projects", id, "canon", "drafts", draft]) => {
            app.delete_canon_draft(
                subsessions::decode_component(id)?,
                subsessions::decode_component(draft)?,
            )
            .await?
        }
        _ => {
            return Err(HttpError::public(
                405,
                "method_not_allowed",
                "Method not allowed.",
            ));
        }
    };
    json(
        StatusCode::OK,
        ApiEnvelope {
            protocol_version: APP_PROTOCOL_VERSION,
            data,
        },
    )
}
