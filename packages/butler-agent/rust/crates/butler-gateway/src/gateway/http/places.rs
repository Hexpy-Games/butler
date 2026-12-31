//! Authenticated place search.
use super::*;
use crate::gateway::protocol::{APP_PROTOCOL_VERSION, ApiEnvelope};

pub(super) async fn route(
    state: Arc<HttpState>,
    request: Request<Body>,
) -> Result<Response, HttpError> {
    if request.method() != Method::GET {
        return Err(HttpError::public(404, "not_found", "Route not found."));
    }
    let query = query(request.uri()).remove("q").unwrap_or_default();
    if query.chars().count() > 100 {
        return Err(HttpError::public(
            400,
            "invalid_query",
            "Query is too long.",
        ));
    }
    let data = state.application.search_places(query).await?;
    json(
        StatusCode::OK,
        ApiEnvelope {
            protocol_version: APP_PROTOCOL_VERSION,
            data,
        },
    )
}
