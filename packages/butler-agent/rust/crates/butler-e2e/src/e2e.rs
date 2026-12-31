//! Harness facade. See the crate docs and `README.md`.

pub mod agent;
pub mod binary;
pub mod cassette;
pub mod chatgpt_wire;
pub mod cloud_worker;
pub mod config;
pub mod events;
pub mod executable;
pub mod fake_butler_cloud;
pub mod fake_chatgpt;
pub mod fake_env;
pub mod fake_imap;
pub mod fake_servers;
pub mod faults;
pub mod fixtures;
pub mod gateway;
pub mod git;
pub mod hedge;
pub mod install_fixture;
pub mod installation;
pub mod live;
pub mod matching;
pub mod mcp;
pub mod media;
pub mod provider;
pub mod readiness;
pub mod remote_home;
pub mod sandbox;
pub mod sanitize;
pub mod scenario;
pub mod security;
pub mod ssh_shim;
pub mod sshd;
pub mod static_catalog;
pub mod stop_intent;
pub mod task_graph;

use sha2::{Digest, Sha256};

pub async fn listening_tcp_ports(pid: u32) -> std::io::Result<std::collections::BTreeSet<u16>> {
    tokio::task::spawn_blocking(move || butler_platform::instance::listening_tcp_ports(pid))
        .await
        .map_err(std::io::Error::other)?
}

/// A failure of the harness itself (setup, strict-replay miss, missing
/// cassette), as opposed to a product assertion failure.
pub struct HarnessError(pub String);

impl std::fmt::Debug for HarnessError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "HARNESS_ERROR: {}", self.0)
    }
}

impl std::fmt::Display for HarnessError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "HARNESS_ERROR: {}", self.0)
    }
}

impl std::error::Error for HarnessError {}

pub fn harness_error(message: impl Into<String>) -> HarnessError {
    HarnessError(message.into())
}

impl From<std::io::Error> for HarnessError {
    fn from(error: std::io::Error) -> Self {
        Self(format!("io: {error}"))
    }
}

impl From<serde_json::Error> for HarnessError {
    fn from(error: serde_json::Error) -> Self {
        Self(format!("json: {error}"))
    }
}

impl From<rusqlite::Error> for HarnessError {
    fn from(error: rusqlite::Error) -> Self {
        Self(format!("sqlite: {error}"))
    }
}

impl From<reqwest::Error> for HarnessError {
    fn from(error: reqwest::Error) -> Self {
        use std::fmt::Write;
        // The cause tells a refused connection from a closed one or a timeout.
        let mut message = format!("http: {error}");
        let mut source = std::error::Error::source(&error);
        while let Some(cause) = source {
            let _ = write!(message, ": {cause}");
            source = cause.source();
        }
        Self(message)
    }
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    Sha256::digest(bytes)
        .iter()
        .fold(String::with_capacity(64), |mut out, byte| {
            let _ = write!(out, "{byte:02x}");
            out
        })
}

/// A per-run random token the provider recording cannot contain.
pub fn nonce() -> String {
    format!("N{}", &uuid::Uuid::new_v4().simple().to_string()[..10])
}
