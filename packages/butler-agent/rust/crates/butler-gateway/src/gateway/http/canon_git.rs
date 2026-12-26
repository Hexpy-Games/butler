use super::router::Handler;
use super::*;

pub(super) const ROUTES: &[(&str, Handler)] = &[
    ("/projects/{id}/canon/git", Handler::CanonGit),
    ("/projects/{id}/canon/git/candidates", Handler::CanonGit),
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
    let remote = url::form_urlencoded::parse(uri.query().unwrap_or_default().as_bytes())
        .any(|(key, value)| key == "remote" && value == "1");
    let data = match (request.method(), parts.as_slice()) {
        (&Method::GET, ["projects", id, "canon", "git"]) => {
            app.canon_git(subsessions::decode_component(id)?, remote)
                .await?
        }
        (&Method::GET, ["projects", id, "canon", "git", "candidates"]) => {
            app.canon_git_candidates(subsessions::decode_component(id)?, remote)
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
