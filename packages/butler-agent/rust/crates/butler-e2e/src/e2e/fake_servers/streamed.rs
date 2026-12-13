//! Streamed chat completion answers of the local model stand-in.

use std::convert::Infallible;
use std::time::Duration;

use axum::body::{Body, Bytes};
use axum::http::{Response, StatusCode};
use futures_util::stream;
use serde_json::{Value, json};

/// How one streamed answer ends.
#[derive(Clone, Copy)]
pub(super) enum StreamEnd {
    Done,
    FinishOnly,
    Cut,
}

/// `text/event-stream` chunks: the role, the reasoning then the answer one
/// word at a time, the finish reason, then `[DONE]` (as `end` says); each
/// after `delay`.
pub(super) fn stream_response(
    model: &str,
    reasoning: Option<&str>,
    answer: &str,
    finish_reason: &str,
    delay: Duration,
    end: StreamEnd,
) -> Response<Body> {
    let chunk = |delta: Value, finish: Value| {
        let event = json!({
            "id": "chatcmpl-e2e", "object": "chat.completion.chunk", "created": 1_759_000_000,
            "model": model, "system_fingerprint": "fp_e2e",
            "choices": [{"index": 0, "delta": delta, "finish_reason": finish}]
        });
        format!("data: {event}\n\n")
    };
    let mut frames = vec![chunk(
        json!({"role": "assistant", "content": ""}),
        Value::Null,
    )];
    frames.extend(
        reasoning
            .unwrap_or_default()
            .split_inclusive(' ')
            .map(|word| chunk(json!({"reasoning_content": word}), Value::Null)),
    );
    frames.extend(
        answer
            .split_inclusive(' ')
            .map(|word| chunk(json!({"content": word}), Value::Null)),
    );
    match end {
        StreamEnd::Cut => frames.truncate(3),
        StreamEnd::FinishOnly => frames.push(chunk(json!({}), json!(finish_reason))),
        StreamEnd::Done => {
            frames.push(chunk(json!({}), json!(finish_reason)));
            frames.push("data: [DONE]\n\n".to_owned());
        }
    }
    let body = stream::unfold(frames.into_iter(), move |mut frames| async move {
        let frame = frames.next()?;
        tokio::time::sleep(delay).await;
        Some((Ok::<_, Infallible>(Bytes::from(frame)), frames))
    });
    Response::builder()
        .status(StatusCode::OK)
        .header("content-type", "text/event-stream")
        .header("cache-control", "no-cache")
        .body(Body::from_stream(body))
        .unwrap_or_default()
}
