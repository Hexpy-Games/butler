//! What the stores outside the App database hold of a deleted conversation.
use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;

use crate::gateway::ApplicationFuture;

/// Exact identities of a deleted conversation and the work below it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppPurgeKeys {
    pub sessions: BTreeSet<String>, // runtime session ids: the chat and its worker tree
    pub conversations: BTreeSet<String>, // conversation store session ids
    pub messages: BTreeSet<String>, // conversation store message ids
    pub turns: BTreeSet<String>,    // turn ids of both stores
    pub tool_outputs: BTreeSet<String>, // stored tool output artifact ids
}

impl AppPurgeKeys {
    pub fn merge(&mut self, other: Self) {
        self.sessions.extend(other.sessions);
        self.conversations.extend(other.conversations);
        self.messages.extend(other.messages);
        self.turns.extend(other.turns);
        self.tool_outputs.extend(other.tool_outputs);
    }
}

pub trait AppConversationPurge: Send + Sync + 'static {
    /// Reads the identities still stored. Fails while any turn of the tree is live.
    fn capture(&self, session: String) -> ApplicationFuture<AppPurgeKeys>;
    /// The chat's runtime session and every worker session below it, live or not.
    fn tree(&self, session: String) -> ApplicationFuture<BTreeSet<String>>;
    /// The turns of these sessions that are still live, each after its session.
    fn live_turns(&self, sessions: BTreeSet<String>) -> ApplicationFuture<Vec<(String, String)>>;
    /// Hides what is stored of these sessions from every reader of
    /// conversations, before its removal and also while turns are live.
    fn hide(&self, sessions: BTreeSet<String>) -> ApplicationFuture<()>;
    /// Removes what the stores outside the App database hold for exactly these
    /// keys. Every store is tried; the first failure is returned. True while a
    /// running memory extraction still holds an input quoting the chat.
    fn purge(&self, keys: AppPurgeKeys) -> ApplicationFuture<bool>;
    /// Removes the prompt copies made before `cut`. True while a running turn
    /// still uses one.
    fn purge_working_copies(&self, cut: String) -> ApplicationFuture<bool>;
    /// Keeps new replies waiting until the value is dropped. `None` while one runs.
    fn hold_replies(&self) -> Option<Box<dyn Send>>;
    /// Rewrites, once each, the files of those stores that may still hold deleted text in freed pages.
    /// False when a running reply left some for later.
    fn rewrite_stores(&self, stop: CancellationToken) -> ApplicationFuture<bool>;
    /// Empties the write-ahead logs of those stores.
    fn empty_logs(&self) -> ApplicationFuture<()>;
    /// A permanent deletion was committed: background model work that reads
    /// remembered text is cancelled and held back.
    fn deletion_accepted(&self);
    /// Read before looking for unfinished deletions.
    fn deletion_epoch(&self) -> u64;
    /// No deletion accepted up to `epoch` is unfinished.
    fn deletions_finished(&self, epoch: u64);
}
