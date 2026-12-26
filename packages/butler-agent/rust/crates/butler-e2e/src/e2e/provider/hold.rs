//! Explicit reply barriers for deterministic concurrent stub scenarios.
use crate::e2e::cassette::MatchKey;
use serde_json::Value;
use tokio::sync::oneshot;

/// Releases a single held provider reply; dropping it also releases the reply.
#[must_use]
pub struct ReplyGate(Option<oneshot::Sender<()>>);

impl ReplyGate {
    pub fn release(mut self) {
        if let Some(sender) = self.0.take() {
            let _ = sender.send(());
        }
    }
}

#[derive(Default)]
pub(super) struct Holds(Vec<(String, bool, bool, Only, oneshot::Receiver<()>)>);

/// Which requests may take a hold.
type Only = fn(&Value) -> bool;

impl Holds {
    pub(super) fn reply(&mut self, user: &str, after_tool: bool, turn_only: bool) -> ReplyGate {
        self.add(user, after_tool, turn_only, |_| true)
    }

    pub(super) fn add(
        &mut self,
        user: &str,
        after_tool: bool,
        turn_only: bool,
        only: Only,
    ) -> ReplyGate {
        let (send, receive) = oneshot::channel();
        self.0
            .push((user.into(), after_tool, turn_only, only, receive));
        ReplyGate(Some(send))
    }

    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(super) fn take(
        &mut self,
        key: &MatchKey,
        background: bool,
        request: &Value,
    ) -> Option<oneshot::Receiver<()>> {
        let index = self
            .0
            .iter()
            .position(|(user, after_tool, turn_only, only, _)| {
                only(request)
                    && key.user_request.contains(user)
                    && (!after_tool || key.round.iter().any(|kind| kind == "function_call_output"))
                    && !(*turn_only && background)
            })?;
        Some(self.0.remove(index).4)
    }
}
