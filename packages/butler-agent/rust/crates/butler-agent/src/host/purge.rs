//! The stores outside the App database that a permanently deleted chat leaves
//! data in: conversation store, turn store, session bindings, files, and what
//! memory, the profile and feedback learned from it alone.
mod files;

use std::{collections::BTreeSet, path::PathBuf, sync::Arc};

use butler_gateway::gateway::{
    AppConversationPurge, AppPurgeKeys, ApplicationFuture, GatewayApplicationError, InboundQueue,
};
use butler_memory::cognition::{
    RememberedRuleOwner, UnfinishedDeletions, purge_conversations, rewrite_graphs,
};
use butler_memory::profile::ProfileService;
use butler_turn::btcc::{Btcc, SqlitePurgeRepository};
use butler_turn::conversation::AgentConversationStore;
use butler_turn::workspace::SessionBindingStore;
use tokio_util::sync::CancellationToken;

use super::guided::work_streams::WorkStreams;
use super::memory_jobs::continuity::Continuity;
use super::memory_jobs::daily::DailyCognitionJobs;

#[derive(Clone)]
pub(super) struct ConversationPurge {
    pub turns: Arc<SqlitePurgeRepository>,
    pub btcc: Btcc,
    pub conversations: Arc<AgentConversationStore>,
    pub bindings: SessionBindingStore,
    pub inbound: Arc<InboundQueue>,
    pub work_streams: Arc<WorkStreams>,
    pub data_root: PathBuf,
    pub rules: Arc<RememberedRuleOwner>,
    pub daily: Arc<DailyCognitionJobs>,
    pub profile: Arc<ProfileService>,
    pub continuity: Arc<Continuity>,
    /// Cancelled at shutdown; ends the waits for memory write leases.
    pub stop: CancellationToken,
    /// Holds back memory extraction and consolidation while a deletion is unfinished.
    pub deletions: Arc<UnfinishedDeletions>,
}

impl AppConversationPurge for ConversationPurge {
    fn capture(&self, session: String) -> ApplicationFuture<AppPurgeKeys> {
        let this = self.clone();
        Box::pin(async move { this.read_keys(session).await })
    }

    fn tree(&self, session: String) -> ApplicationFuture<BTreeSet<String>> {
        let this = self.clone();
        Box::pin(async move {
            this.turns
                .tree(session)
                .await
                .map_err(GatewayApplicationError::internal_from)
        })
    }

    fn live_turns(&self, sessions: BTreeSet<String>) -> ApplicationFuture<Vec<(String, String)>> {
        let this = self.clone();
        Box::pin(async move {
            this.turns
                .live_turns(sessions)
                .await
                .map_err(GatewayApplicationError::internal_from)
        })
    }

    fn hide(&self, sessions: BTreeSet<String>) -> ApplicationFuture<()> {
        let this = self.clone();
        Box::pin(async move {
            let conversations = this
                .conversations
                .mark_deleted(sessions.into_iter().collect())
                .await
                .map_err(GatewayApplicationError::internal_from)?;
            // A fold under way must not send the text it has read.
            this.continuity
                .forget_conversations(conversations)
                .await
                .map_err(GatewayApplicationError::internal_from)
        })
    }

    fn purge(&self, keys: AppPurgeKeys) -> ApplicationFuture<bool> {
        let this = self.clone();
        Box::pin(async move { this.remove(keys).await })
    }

    fn purge_working_copies(&self, cut: String) -> ApplicationFuture<bool> {
        let this = self.clone();
        Box::pin(async move {
            let active = {
                let btcc = this.btcc.clone();
                move || btcc.active_turns()
            };
            this.turns
                .purge_working_copies(cut, active)
                .await
                .map_err(GatewayApplicationError::internal_from)
        })
    }

    fn hold_replies(&self) -> Option<Box<dyn Send>> {
        self.btcc
            .hold_replies()
            .map(|held| Box::new(held) as Box<dyn Send>)
    }

    fn rewrite_stores(&self, stop: CancellationToken) -> ApplicationFuture<bool> {
        let this = self.clone();
        Box::pin(async move {
            let mut failures = Failures::default();
            let hold = || this.btcc.hold_replies();
            let turns = failures.note("turns", this.turns.rewrite(hold, &stop).await);
            let conversations = failures.note(
                "conversations",
                this.conversations.rewrite(hold, &stop).await,
            );
            let graphs = failures.note(
                "memory",
                rewrite_graphs(
                    &this.data_root,
                    &this.daily.paths,
                    this.daily.coordinator(),
                    hold,
                    &stop,
                )
                .await,
            );
            if [turns, conversations, graphs].contains(&Some(false)) {
                return Ok(false);
            }
            failures.0.map_or(Ok(true), Err)
        })
    }

    fn empty_logs(&self) -> ApplicationFuture<()> {
        let this = self.clone();
        Box::pin(async move {
            this.conversations
                .empty_wal()
                .await
                .map_err(GatewayApplicationError::internal_from)?;
            this.turns
                .empty_wal()
                .await
                .map_err(GatewayApplicationError::internal_from)
        })
    }

    fn deletion_accepted(&self) {
        self.deletions.accepted();
    }

    fn deletion_epoch(&self) -> u64 {
        self.deletions.epoch()
    }

    fn deletions_finished(&self, epoch: u64) {
        self.deletions.finished(epoch);
    }
}

impl ConversationPurge {
    /// Fails while a turn of the tree is live or a claimed inbound event of it
    /// is still being handled; its waiting events are withdrawn.
    async fn read_keys(&self, session: String) -> Result<AppPurgeKeys, GatewayApplicationError> {
        let turns = self
            .turns
            .capture(session)
            .await
            .map_err(GatewayApplicationError::internal_from)?;
        let claimed = self
            .inbound
            .withdraw_sessions_async(turns.sessions.clone())
            .await
            .map_err(GatewayApplicationError::internal_from)?;
        if claimed {
            return Err(GatewayApplicationError::internal_from(
                std::io::Error::other("A message of the deleted conversation is still handled"),
            ));
        }
        let conversations = self
            .conversations
            .purge_keys(turns.sessions.iter().cloned().collect())
            .await
            .map_err(GatewayApplicationError::internal_from)?;
        let mut keys = AppPurgeKeys {
            sessions: turns.sessions,
            turns: turns.turns,
            tool_outputs: turns.tool_outputs,
            ..AppPurgeKeys::default()
        };
        keys.conversations.extend(conversations.conversations);
        keys.messages.extend(conversations.messages);
        keys.turns.extend(conversations.turns);
        Ok(keys)
    }

    /// Every step runs, so that one failing store keeps no other's text; the
    /// first failure is returned, and a later attempt repeats every step.
    async fn remove(&self, keys: AppPurgeKeys) -> Result<bool, GatewayApplicationError> {
        let mut failures = Failures::default();
        let sessions = keys.sessions.clone();
        failures.note(
            "conversations",
            self.conversations
                .purge_conversations(
                    keys.conversations.iter().cloned().collect(),
                    sessions.iter().cloned().collect(),
                )
                .await,
        );
        failures.note(
            "turns",
            self.turns.purge(sessions.clone(), keys.turns.clone()).await,
        );
        for session in &sessions {
            failures.note("bindings", self.bindings.delete_session(session).await);
        }
        failures.note(
            "work_streams",
            self.work_streams.purge_sessions(sessions.clone()).await,
        );
        let data_root = self.data_root.clone();
        let (conversations, messages) = (keys.conversations.clone(), keys.messages.clone());
        let files = tokio::task::spawn_blocking(move || files::remove(&data_root, &keys)).await;
        if let Some(removed) = failures.note("files", files) {
            failures.note("files", removed);
        }
        let quoted = self
            .forget_learned(&mut failures, sessions, conversations, messages)
            .await;
        failures.0.map_or(Ok(quoted), Err)
    }

    /// Rules, memory, profile, feedback and continuity, in that order. `true`
    /// when a running memory extraction still quotes the deleted chat.
    async fn forget_learned(
        &self,
        failures: &mut Failures,
        sessions: BTreeSet<String>,
        conversations: BTreeSet<String>,
        messages: BTreeSet<String>,
    ) -> bool {
        failures.note(
            "rules",
            self.rules
                .purge_sessions(sessions, self.stop.child_token())
                .await,
        );
        let quoted = failures.note(
            "memory",
            purge_conversations(
                &self.data_root,
                &self.daily.paths,
                self.daily.coordinator(),
                conversations.clone(),
                self.stop.child_token(),
            )
            .await,
        );
        failures.note(
            "profile",
            self.profile.purge_messages(messages.clone()).await,
        );
        failures.note("feedback", self.daily.feedback().purge(messages).await);
        failures.note(
            "continuity",
            self.continuity.forget_conversations(conversations).await,
        );
        quoted.unwrap_or(false)
    }
}

/// The first failed step of a purge; every one is logged by name.
#[derive(Default)]
struct Failures(Option<GatewayApplicationError>);

impl Failures {
    fn note<T, E: std::error::Error + Send + Sync + 'static>(
        &mut self,
        step: &'static str,
        result: Result<T, E>,
    ) -> Option<T> {
        match result {
            Ok(value) => Some(value),
            Err(error) => {
                tracing::warn!(step, "A purge step failed");
                self.0
                    .get_or_insert_with(|| GatewayApplicationError::internal_from(error));
                None
            }
        }
    }
}
