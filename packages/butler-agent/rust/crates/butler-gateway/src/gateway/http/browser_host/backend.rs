//! Which browser serves a call: the attached App (or the hidden App host,
//! started for it when the App is installed), or Butler's own headless
//! browser when no App is attached. A tab stays on the backend that opened
//! it, and a conversation's turn keeps the backend it started with, so a
//! task never switches browsers midway.
use super::{
    HttpError, HttpState, Inner,
    agent_calls::response,
    url_policy::{enforce_result_policy, permitted_url},
};
use axum::response::Response;
use serde_json::{Value, json};
use std::{sync::Arc, time::Duration};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Backend {
    App,
    Headless,
}

/// Tab ops go where the tab lives; new tabs follow the turn's pin, then the
/// conversation's live tabs, then the attached App, then headless.
pub(super) fn select(
    state: &HttpState,
    hub: &mut Inner,
    frame: &Value,
    app_alive: bool,
) -> Backend {
    let Some(headless) = state
        .headless
        .as_ref()
        .filter(|h| h.enabled() || h.has_tabs())
    else {
        return Backend::App;
    };
    let op = frame["op"].as_str().unwrap_or("");
    let session = frame["session"].as_str().unwrap_or("");
    // Sign-in is the App's: grants are gateway-local, signed-in tabs exist
    // only in the App browser. Without the App, headless refuses signed-in.
    let signed_in = op == "tab.open"
        && (frame["args"]["signed_in"] == true || frame["args"]["profile"] == "signed_in");
    if matches!(op, "signin.grant" | "pay.allow_site") || signed_in && hub.host.is_some() {
        return Backend::App;
    }
    if !matches!(op, "tab.open" | "tabs.list" | "owner.closed") {
        let tab = frame["tab"].as_str().unwrap_or("");
        if !hub.tabs.contains(tab) && headless.tab(tab).is_some() {
            return Backend::Headless;
        }
        if !hub.tabs.contains(tab)
            && hub.host.is_none()
            && hub.tabs.owned(session).is_empty()
            && !app_alive
        {
            return Backend::Headless;
        }
        return Backend::App;
    }
    let turn = frame["turn_id"].as_str().unwrap_or("").to_owned();
    if let Some((pinned_turn, backend)) = hub.pins.get(session)
        && *pinned_turn == turn
    {
        return *backend;
    }
    let backend = if !headless.owned(session).is_empty() {
        Backend::Headless
    } else if !hub.tabs.owned(session).is_empty() || hub.host.is_some() || app_alive {
        Backend::App
    } else {
        Backend::Headless
    };
    if op == "tab.open" {
        hub.pins.insert(session.to_owned(), (turn, backend));
    }
    backend
}

/// Serves the call on the headless browser when that backend is chosen;
/// otherwise hands the frame back for the App path.
pub(super) async fn route(
    state: &Arc<HttpState>,
    frame: Value,
    op: &str,
    session: &str,
    count: usize,
) -> Result<Result<Response, Value>, HttpError> {
    if op == "owner.closed"
        && let Some(headless) = state.headless.clone()
    {
        headless.close_owner(session).await;
        let attached = state
            .browser
            .0
            .lock()
            .map_err(|_| HttpError::Internal)?
            .host
            .is_some();
        if frame["schedule_browser"]["headless"] == true || !attached {
            return response(0, json!({"status":"ok"})).map(Ok);
        }
    }
    if frame["schedule_browser"]["headless"] == true {
        if state
            .headless
            .as_ref()
            .is_some_and(|headless| headless.enabled())
        {
            return headless_call(state.clone(), frame, op, session, count)
                .await
                .map(Ok);
        }
        return response(
            count,
            json!({"status":"not_dispatched","reason":"headless_unavailable"}),
        )
        .map(Ok);
    }
    if op == "tab.open" {
        super::hidden::ensure(state, Some(&frame)).await;
    }
    super::hidden::await_app(state, Duration::from_millis(deadline(op, &frame["args"]))).await;
    let app_alive = super::hidden::app_alive(state);
    let backend = {
        let mut hub = state.browser.0.lock().map_err(|_| HttpError::Internal)?;
        select(state, &mut hub, &frame, app_alive)
    };
    if backend == Backend::Headless {
        return headless_call(state.clone(), frame, op, session, count)
            .await
            .map(Ok);
    }
    if let Some(refused) = super::hidden::refusal(state, &frame, op) {
        return response(count, refused).map(Ok);
    }
    Ok(Err(frame))
}

fn deadline(op: &str, args: &Value) -> u64 {
    match op {
        "tab.open" => 20000,
        "tab.act" => 30000,
        "tab.observe" if args["settle"] == true => 8000,
        "tab.read" => 8000,
        "tab.image_collect" => 15000,
        _ => 5000,
    }
}

/// One call on the headless browser, behind the same fences as the App's.
pub(super) async fn headless_call(
    state: Arc<HttpState>,
    mut frame: Value,
    op: &str,
    session: &str,
    count: usize,
) -> Result<Response, HttpError> {
    let (Some(headless), Some(origin)) = (
        state.headless.clone(),
        super::signed_in::content_origin(&state),
    ) else {
        return response(count, json!({"status":"unavailable","reason":"no_browser"}));
    };
    let tab_id = frame["tab"].as_str().unwrap_or("").to_owned();
    if !matches!(op, "tab.open" | "tabs.list" | "owner.closed") {
        let owned = headless
            .tab(&tab_id)
            .filter(|tab| tab["owner"] == format!("conversation:{session}").as_str());
        let Some(tab) = owned else {
            return response(
                count,
                json!({"status":"not_dispatched","reason":"not_your_tab","your_tabs":headless.owned(session),
                "recovery":"No tab of this conversation has that id. Retry with one of your_tabs copied exactly (never shorten or retype an id), or call browser_tabs."}),
            );
        };
        if matches!(
            op,
            "tab.observe"
                | "tab.read"
                | "tab.zoom"
                | "tab.screenshot"
                | "tab.image_collect"
                | "tab.devtools"
                | "tab.prepare"
                | "tab.act"
                | "tab.dialog"
        ) {
            let preview = state
                .background_commands
                .owned(session, tab["preview"].as_str().unwrap_or(""));
            if tab["url"]
                .as_str()
                .is_some_and(|url| !url.is_empty() && !permitted_url(&state, session, url, preview))
            {
                return response(
                    count,
                    json!({"status":"not_dispatched","reason":"navigation_denied"}),
                );
            }
            frame["args"]["policy"] = butler_runtime::browser::navigation_policy(
                &origin,
                tab["url"].as_str().unwrap_or(""),
            );
            if preview {
                frame["args"]["policy"]["preview"] = json!(true);
            }
        }
    }
    let limit = deadline(op, &frame["args"]);
    frame["deadline_ms"] = json!(limit);
    frame["id"] = json!(uuid::Uuid::new_v4().to_string());
    let preview = frame["args"]["policy"]["preview"] == true;
    let call = headless.execute(frame);
    let mut result = tokio::select! {
        () = state.shutdown.cancelled() => json!({"status":"unknown","reason":"browser_host_lost"}),
        result = tokio::time::timeout(Duration::from_millis(limit + 500), call) => {
            result.unwrap_or_else(|_| json!({"status":"unknown","reason":"timeout"}))
        }
    };
    if op == butler_runtime::browser::DEVTOOLS_OP {
        super::devtools::finish(&state, session, &mut result);
        return response(count, result);
    }
    enforce_result_policy(&state, session, op, preview, &mut result);
    background(&headless, &tab_id, &mut result);
    super::assets::finish(&state, session, op, &mut result).await?;
    super::shots::keep(&state, session, &mut result).await?;
    response(count, result)
}

/// Butler's own headless browser has no window: the user sees none of its tabs.
fn background(headless: &butler_runtime::browser::Headless, frame_tab: &str, result: &mut Value) {
    let tab = result["tab"].as_str().unwrap_or(frame_tab).to_owned();
    if headless.tab(&tab).is_some() {
        result["seen_by_user"] = json!("background");
    }
}

/// A browser holding all the tabs memory allows: the conversation's own tabs
/// and how to free one, on either backend.
pub(super) fn full_recovery(state: &HttpState, session: &str, result: &mut Value) {
    if result["reason"] != "tab_budget_exhausted" {
        return;
    }
    let mut tabs = state
        .browser
        .0
        .lock()
        .map(|hub| hub.tabs.owned(session))
        .unwrap_or_default();
    if let Some(headless) = &state.headless {
        tabs.extend(headless.owned(session));
    }
    result["your_tabs"] = json!(tabs);
    result["recovery"] = json!(
        "Every tab this machine allows is in use right now. Close tabs in your_tabs you have finished with (browser_close), or wait for a running step to finish, then open again."
    );
}

/// Whether `session` may see `tab` on either backend.
pub(super) fn owns(state: &HttpState, hub: &Inner, session: &str, tab: &str) -> bool {
    hub.tabs.check(session, tab, "tab.observe").is_ok()
        || state
            .headless
            .as_ref()
            .and_then(|h| h.tab(tab))
            .is_some_and(|t| t["owner"] == format!("conversation:{session}").as_str())
}
