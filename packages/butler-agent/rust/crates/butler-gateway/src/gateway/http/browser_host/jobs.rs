//! Background command lifetime on the gateway: session archive and delete stop
//! a session's jobs; job changes refresh the session and close viewer tabs.
use super::{HttpError, HttpState};
use serde_json::json;
use std::sync::Arc;

/// Closes a closed viewer mount's tabs on the attached host and waits for its
/// answer, sent after the tab change it published.
pub(super) async fn close_on_host(state: &Arc<HttpState>, session: &str, id: &str) {
    let call = uuid::Uuid::new_v4().to_string();
    let (sender, receiver) = tokio::sync::oneshot::channel();
    {
        let Ok(mut hub) = state.browser.0.lock() else {
            return;
        };
        let frame =
            json!({"id":call,"op":"preview.closed","session":session,"args":{"preview_id":id}});
        if hub
            .host
            .as_ref()
            .is_none_or(|host| host.try_send(frame).is_err())
        {
            return;
        }
        hub.pending.insert(call.clone(), sender.into());
    }
    let _pending = super::PendingCall {
        state: state.clone(),
        id: call,
    };
    let _ = tokio::time::timeout(std::time::Duration::from_secs(5), receiver).await;
}

pub(in crate::gateway::http) fn observe_job_lifetime(
    state: &Arc<HttpState>,
) -> Result<(), HttpError> {
    let weak = Arc::downgrade(state);
    let runtime = tokio::runtime::Handle::current();
    let events = state.application.subscribe_events(Arc::new(move |event| {
        let envelope = event.envelope();
        if !matches!(
            envelope.event_type.as_str(),
            "session.updated" | "session.permanently_deleted" | "session.cleared"
        ) {
            return;
        }
        let Some(session) = envelope.payload.get("session") else {
            return;
        };
        let Some(id) = session["id"].as_str().map(str::to_owned) else {
            return;
        };
        if let Some(state) = weak.upgrade() {
            // A cleared chat stays open: only what ran for its old content ends.
            if envelope.event_type == "session.cleared" {
                state.background_commands.cancel_session(&id);
                runtime.spawn(async move {
                    state.background_commands.cleanup_closed(&id).await;
                });
                return;
            }
            if session["archived"] != true && envelope.event_type != "session.permanently_deleted" {
                if session["archived"] == false {
                    state.background_commands.reopen(&id);
                }
                return;
            }
            state.background_commands.close(&id);
            runtime.spawn(async move {
                // The lifecycle HTTP path also awaits cleanup and reports failures.
                state.background_commands.cleanup_closed(&id).await;
                super::agent_calls::close_browser(&state, &id).await;
            });
        }
    }))?;
    notify_changes(state);
    let state = state.clone();
    tokio::spawn(async move {
        state.shutdown.cancelled().await;
        drop(events);
    });
    Ok(())
}

/// A job start or exit refreshes its session; a closed mount closes its tabs.
fn notify_changes(state: &Arc<HttpState>) {
    let weak = Arc::downgrade(state);
    let runtime = tokio::runtime::Handle::current();
    state
        .background_commands
        .set_notify(Arc::new(move |session, closed| {
            let Some(state) = weak.upgrade() else {
                return;
            };
            let (session, closed) = (session.to_owned(), closed.to_vec());
            runtime.spawn(async move {
                for id in &closed {
                    close_on_host(&state, &session, id).await;
                    if let Some(headless) = &state.headless {
                        headless.close_preview(&session, id).await;
                    }
                }
                let _ = state.application.publish_session_updated(session).await;
            });
        }));
}
