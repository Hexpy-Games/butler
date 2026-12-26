//! Per-turn Streamable HTTP MCP endpoint (`/mcp/turn/{turn_id}`) for external agent loops.

use std::net::SocketAddr;
use std::sync::Arc;

use axum::{
    Extension, Json, Router,
    body::{Body, Bytes},
    extract::{ConnectInfo, State},
    http::{Request, StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::post,
};
use butler_turn::btcc::ExternalClassifyOutcome;
use rmcp::{
    ErrorData as McpError, RoleServer, ServerHandler,
    model::{
        CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, Implementation,
        ListToolsResult, MetaObject, PaginatedRequestParams, ServerCapabilities, ServerConfig,
        Tool,
    },
    service::RequestContext,
    transport::streamable_http_server::{
        StreamableHttpServerConfig, StreamableHttpService, session::never::NeverSessionManager,
    },
};
use serde_json::{Value, json};

use super::{HttpState, listeners};
use crate::gateway::{AppExternalTurnPort, auth};

const TURN_PATH_PREFIXES: &[&str] = &["/mcp/turn/", "/mcp/turn-hook/"];

/// Butler's own bound for a tool result. claude writes a longer one to a file
/// it has no built-in tool to read.
const MAX_RESULT_CHARS: u32 = 50 * 1024;

#[derive(Clone)]
struct TurnId(String);

pub(super) fn router(state: Arc<HttpState>) -> Router {
    let config = StreamableHttpServerConfig::default()
        .with_legacy_session_mode(false)
        .with_json_response(true)
        .enforce_origin_validation()
        .with_cancellation_token(state.shutdown.child_token());
    let port = state.application.external_turns();
    let service = StreamableHttpService::new(
        move || Ok(TurnMcpServer { port: port.clone() }),
        Arc::new(NeverSessionManager::default()),
        config,
    );
    Router::new()
        .route_service("/mcp/turn/{turn_id}", service)
        .route("/mcp/turn-hook/{turn_id}", post(handle_turn_hook))
        .with_state(state.clone())
        .layer(middleware::from_fn_with_state(state, require_turn_auth))
}

async fn require_turn_auth(
    State(state): State<Arc<HttpState>>,
    mut request: Request<Body>,
    next: Next,
) -> Response {
    if request
        .extensions()
        .get::<listeners::TunnelPeer>()
        .is_some()
    {
        return unauthorized();
    }
    let loopback_peer = request
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .is_some_and(|info| info.0.ip().to_canonical().is_loopback());
    if !loopback_peer {
        return unauthorized();
    }
    let Some(turn_id) = parse_turn_id(request.uri().path()) else {
        return unauthorized();
    };
    let Some(token) = request
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(auth::bearer_token)
    else {
        return unauthorized();
    };
    let authorized = state
        .application
        .external_turns()
        .is_some_and(|port| port.authorize(&turn_id, token));
    if !authorized {
        return unauthorized();
    }
    request.extensions_mut().insert(TurnId(turn_id));
    next.run(request).await
}

fn unauthorized() -> Response {
    (StatusCode::UNAUTHORIZED, "Unauthorized").into_response()
}

fn parse_turn_id(path: &str) -> Option<String> {
    TURN_PATH_PREFIXES
        .iter()
        .find_map(|prefix| path.strip_prefix(prefix))
        .filter(|id| !id.is_empty() && !id.contains('/'))
        .map(str::to_owned)
}

async fn handle_turn_hook(
    State(state): State<Arc<HttpState>>,
    Extension(TurnId(turn_id)): Extension<TurnId>,
    body: Bytes,
) -> Json<Value> {
    let Ok(payload) = serde_json::from_slice::<Value>(&body) else {
        return hook_reply("deny", "Invalid PreToolUse hook payload.");
    };
    let Some(tool_name) = payload
        .get("tool_name")
        .and_then(Value::as_str)
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
    else {
        return hook_reply("deny", "Missing tool_name in PreToolUse hook payload.");
    };
    let Some(port) = state.application.external_turns() else {
        return hook_reply("deny", "External turn port unavailable.");
    };
    match port.classify(turn_id, tool_name).await {
        Ok(ExternalClassifyOutcome::Allow) => hook_reply("allow", "Butler's own tool."),
        Ok(ExternalClassifyOutcome::Deny(reason)) => hook_reply("deny", &reason),
        Err(_) => hook_reply("deny", "Hook classification failed."),
    }
}

fn hook_reply(decision: &str, reason: &str) -> Json<Value> {
    Json(json!({
        "hookSpecificOutput": {
            "hookEventName": "PreToolUse",
            "permissionDecision": decision,
            "permissionDecisionReason": reason
        }
    }))
}

#[derive(Clone)]
struct TurnMcpServer {
    port: Option<Arc<dyn AppExternalTurnPort>>,
}

impl TurnMcpServer {
    fn require_port(&self) -> Result<&Arc<dyn AppExternalTurnPort>, McpError> {
        self.port
            .as_ref()
            .ok_or_else(|| McpError::internal_error("external turn port unavailable", None))
    }

    fn turn_id(context: &RequestContext<RoleServer>) -> Result<String, McpError> {
        let parts = context
            .extensions
            .get::<axum::http::request::Parts>()
            .ok_or_else(|| McpError::internal_error("missing http request parts", None))?;
        parts
            .extensions
            .get::<TurnId>()
            .map(|id| id.0.clone())
            .or_else(|| parse_turn_id(parts.uri.path()))
            .ok_or_else(|| McpError::invalid_params("missing turn id", None))
    }
}

impl ServerHandler for TurnMcpServer {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("butler", "1.0.0"))
    }

    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, McpError> {
        let turn_id = Self::turn_id(&context)?;
        let port = self.require_port()?;
        let descriptors = port
            .list(turn_id)
            .await
            .map_err(|error| McpError::internal_error(error.to_string(), None))?;
        let mut meta = MetaObject::default();
        meta.0.insert(
            "anthropic/maxResultSizeChars".into(),
            MAX_RESULT_CHARS.into(),
        );
        let tools = descriptors
            .into_iter()
            .map(|tool| {
                Tool::new(tool.name, tool.description, Arc::new(tool.parameters))
                    .with_meta(meta.clone())
            })
            .collect();
        Ok(ListToolsResult {
            tools,
            ..Default::default()
        })
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, McpError> {
        let turn_id = Self::turn_id(&context)?;
        let port = self.require_port()?;
        let result = port
            .call(
                turn_id,
                request.name.into_owned(),
                request.arguments.unwrap_or_default(),
            )
            .await
            .map_err(|error| McpError::internal_error(error.to_string(), None))?;
        let text = match result {
            Value::String(text) => text,
            other => serde_json::to_string(&other)
                .map_err(|error| McpError::internal_error(error.to_string(), None))?,
        };
        Ok(CallToolResult::success(vec![ContentBlock::text(text)]).into())
    }
}
