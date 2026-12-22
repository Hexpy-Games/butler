//! Model providers and MCP clients: everything that talks to an LLM endpoint.
//!
//! [`models`] owns the model catalog, provider configuration and credentials,
//! the provider HTTP clients and prompt-usage accounting, and implements the
//! BTCC model-round port. [`mcp_client`] manages the MCP server registry and
//! client sessions that expose external tools.

pub mod mcp_client;
pub mod models;
