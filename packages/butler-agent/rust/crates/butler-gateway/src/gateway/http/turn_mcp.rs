//! Per-turn Streamable HTTP MCP endpoint (`/mcp/turn/{turn_id}`) for external agent loops.

use std::net::SocketAddr;
use std::sync::Arc;

use axum::{
    Router,
    body::Body,
    extract::{ConnectInfo, State},
    http::{Request, StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
};
use rmcp::{
    ErrorData as McpError, RoleServer, ServerHandler,
    model::{
        CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, Implementation,
        ListToolsResult, PaginatedRequestParams, ServerCapabilities, ServerConfig, Tool,
    },
    service::RequestContext,
    transport::streamable_http_server::{
        StreamableHttpServerConfig, StreamableHttpService, session::never::NeverSessionManager,
    },
};
use serde_json::Value;

use super::{HttpState, listeners};
use crate::gateway::{AppExternalTurnPort, auth};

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
    path.strip_prefix("/mcp/turn/")
        .filter(|id| !id.is_empty() && !id.contains('/'))
        .map(str::to_owned)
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
        let tools = descriptors
            .into_iter()
            .map(|tool| Tool::new(tool.name, tool.description, Arc::new(tool.parameters)))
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
