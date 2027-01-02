//! Authenticated place search, by name (`q`) or by time zone (`zone`).
use super::*;
use crate::gateway::PlaceLookup;
use crate::gateway::protocol::{APP_PROTOCOL_VERSION, ApiEnvelope};

pub(super) async fn route(
    state: Arc<HttpState>,
    request: Request<Body>,
) -> Result<Response, HttpError> {
    if request.method() != Method::GET {
        return Err(HttpError::public(404, "not_found", "Route not found."));
    }
    let mut params = query(request.uri());
    let lookup = match (params.remove("q"), params.remove("zone")) {
        (Some(text), None) => PlaceLookup::Name(bounded(text)?),
        (None, Some(zone)) => PlaceLookup::Zone(bounded(zone)?),
        _ => return Err(invalid_query("Give either q or zone.")),
    };
    let data = state.application.places(lookup).await?;
    json(
        StatusCode::OK,
        ApiEnvelope {
            protocol_version: APP_PROTOCOL_VERSION,
            data,
        },
    )
}

fn bounded(value: String) -> Result<String, HttpError> {
    if value.chars().count() > 100 {
        return Err(invalid_query("Query is too long."));
    }
    Ok(value)
}

fn invalid_query(message: &'static str) -> HttpError {
    HttpError::public(400, "invalid_query", message)
}
