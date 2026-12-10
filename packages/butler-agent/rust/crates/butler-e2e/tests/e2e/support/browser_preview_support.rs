//! Allocate a preview port and call preview operations.
#![allow(
    dead_code,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "E2E helpers shared by several test binaries; test assertions"
)]

use butler_e2e::e2e::{HarnessError, security::AdminClient};
use reqwest::Method;
use serde_json::{Value, json};

pub(crate) fn port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}
pub(crate) async fn call(
    admin: &AdminClient,
    session: &str,
    op: &str,
    args: Value,
) -> Result<Value, HarnessError> {
    let response = admin
        .send(
            Method::POST,
            "/internal/browser/calls",
            Some(json!({"op":op,"session":session,"args":args})),
            &[],
        )
        .await?;
    assert_eq!(response.status, 200);
    Ok(response.body)
}
