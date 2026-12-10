//! Read the next JSON event frame from a browser stream.
#![allow(
    dead_code,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "E2E helpers shared by several test binaries; test assertions"
)]

use butler_e2e::e2e::HarnessError;
use reqwest::Response;
use serde_json::Value;

pub(crate) async fn next_frame(
    stream: &mut Response,
    buffer: &mut String,
) -> Result<Value, HarnessError> {
    loop {
        if let Some(end) = buffer.find("\n\n") {
            let event = buffer[..end].to_owned();
            buffer.drain(..end + 2);
            if let Some(data) = event.lines().find_map(|line| line.strip_prefix("data: ")) {
                return Ok(serde_json::from_str(data)?);
            }
        } else {
            let chunk = stream.chunk().await?.expect("browser host frame");
            buffer.push_str(std::str::from_utf8(&chunk).unwrap());
        }
    }
}
