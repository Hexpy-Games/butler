//! Which page URLs a conversation's tab may be on, checked before and after each call.
use super::HttpState;
use serde_json::{Value, json};

pub(super) fn permitted_url(state: &HttpState, session: &str, raw: &str, preview: bool) -> bool {
    butler_runtime::browser::public_url(raw).is_ok()
        || url::Url::parse(raw).is_ok_and(|u| {
            u.scheme() == "http"
                && u.username().is_empty()
                && u.password().is_none()
                && u.host_str() == Some("127.0.0.1")
                && super::super::content::port(state).is_some_and(|port| u.port() == Some(port))
                && (u.path().starts_with("/__o/")
                    || u.path().starts_with("/__p/")
                    || state.background_commands.has_active(session))
        })
        || (preview && butler_runtime::browser::local_url(raw))
}

pub(super) fn enforce_result_policy(
    state: &HttpState,
    session: &str,
    op: &str,
    preview: bool,
    result: &mut Value,
) {
    super::backend::full_recovery(state, session, result);
    let denied = result
        .get("url")
        .and_then(Value::as_str)
        .is_some_and(|url| !permitted_url(state, session, url, preview))
        || result
            .get("frames")
            .and_then(Value::as_array)
            .is_some_and(|frames| {
                frames.iter().any(|frame| {
                    frame
                        .as_str()
                        .or_else(|| frame["url"].as_str())
                        .is_none_or(|url| {
                            butler_runtime::browser::fetched_document(url)
                                && !permitted_url(state, session, url, preview)
                        })
                })
            });
    if !denied {
        return;
    }
    if let Some(tab) = result.get("tab").and_then(Value::as_str) {
        if let Some(headless) = state.headless.clone()
            && headless.tab(tab).is_some()
        {
            let (session, tab) = (session.to_owned(), tab.to_owned());
            drop(tokio::spawn(async move {
                headless.revoke(&session, &tab).await;
            }));
        } else if let Ok(hub) = state.browser.0.lock()
            && let Some(host) = &hub.host
        {
            let _ = host.try_send(json!({"id":uuid::Uuid::new_v4().to_string(),"op":"use.revoked","session":session,"tab":tab,"args":{}}));
        }
    }
    *result = json!({"status":if op == "tab.act" {"unknown"} else {"not_dispatched"},"reason":"navigation_denied"});
}
