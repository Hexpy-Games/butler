//! Local authenticated draft detail and card/tool admission routes.
use super::*;
use crate::gateway::AppCanonDelegate;
pub(super) async fn route(
    state: Arc<HttpState>,
    request: Request<Body>,
    parts: &[&str],
    delegate: Option<AppCanonDelegate>,
) -> Result<Response, HttpError> {
    if let ["canon", "proposals", id] = parts {
        let id = subsessions::decode_component(id)?;
        if !matches!(*request.method(), Method::GET | Method::POST) {
            return Err(HttpError::public(
                405,
                "method_not_allowed",
                "Method not allowed.",
            ));
        }
        let action = match (request.method(), delegate.is_some()) {
            (&Method::GET, true) => "outcome",
            (&Method::GET, false) => "get",
            _ => "resolve",
        };
        let mut input = if action != "resolve" {
            serde_json::json!({})
        } else {
            let bytes = read_body_with_limit(request.into_body(), MAX_REQUEST_BODY_SIZE).await?;
            serde_json::from_slice::<serde_json::Value>(&bytes)
                .map_err(|_| HttpError::invalid_json())?
        };
        if let Some(delegate) = delegate {
            let identity = serde_json::json!({"name":delegate.name,"title":delegate.title});
            input = if action == "outcome" {
                serde_json::json!({"id":id,"delegate":identity})
            } else {
                serde_json::json!({"id":id,"outcome":input["outcome"],"by":"chat","delegate":identity})
            };
        } else {
            input["id"] = serde_json::json!(id);
            input["by"] = serde_json::json!("card");
        }
        let data = state
            .application
            .canon_proposal(action.into(), input)
            .await?;
        return json(
            StatusCode::OK,
            ApiEnvelope {
                protocol_version: APP_PROTOCOL_VERSION,
                data,
            },
        );
    }
    if let ["sessions", session, "canon", action] = parts {
        if request.method() != Method::POST {
            return Err(HttpError::public(
                405,
                "method_not_allowed",
                "Method not allowed.",
            ));
        }
        let bytes = read_body_with_limit(request.into_body(), MAX_REQUEST_BODY_SIZE).await?;
        let mut input: serde_json::Value =
            serde_json::from_slice(&bytes).map_err(|_| HttpError::invalid_json())?;
        input["session_id"] = serde_json::json!(subsessions::decode_component(session)?);
        let data = state
            .application
            .canon_proposal((*action).into(), input)
            .await?;
        return json(
            StatusCode::OK,
            ApiEnvelope {
                protocol_version: APP_PROTOCOL_VERSION,
                data,
            },
        );
    }
    Err(HttpError::public(
        405,
        "method_not_allowed",
        "Method not allowed.",
    ))
}
