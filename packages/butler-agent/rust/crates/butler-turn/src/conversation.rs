//! Canonical Conversation SQLite owner and domain store.

mod admission;
mod codec;
#[cfg(feature = "test-support")]
#[path = "conversation/tests/db_load.rs"]
mod db_load;
mod error;
mod historical_origin;
mod historical_recovery;
mod history_window;
mod imported;
mod messages;
mod outside;
mod purge;
mod schema;
mod sessions;
mod source;
mod source_changes;
mod summaries;
mod text_projection;
mod tool_steps;
pub mod transfer;
mod turn_outcome;
mod turns;
mod types;

pub(crate) use admission::AnswerText;
pub use admission::{
    AdmissionEventVisibility, AdmissionMetric, AdmissionSource, CompletionObservation,
    ConversationAdmissionObserver, ConversationAdmissionTurn, ConversationAdmissionTurnInput,
    ConversationEnvelope, ConversationObserverFuture, ConversationOriginFacts,
    DurableSessionBinding, RuntimeAdmissionEvent, classify_conversation_origin,
    conversation_session_id_for_durable_session,
};
pub use error::{ConversationCode, ConversationError};
pub use historical_origin::classify_historical_origins;
pub use historical_recovery::{
    HistoricalRecoveryInput, plan_historical_recovery, read_historical_app_rows,
    read_historical_transcript_rows,
};
pub use history_window::{
    ContinuityBatch, ContinuityTurn, HistoryWindow, VisibleHistory, omitted_history_notice,
};
pub use imported::OutsideTurn;
pub use purge::ConversationPurgeKeys;
pub use source::{
    Archived, CanonicalMemoryReadBinding, ConversationScalar, ConversationSourceReader,
    MessageOrigins, PageOrder, PublicMemoryScope, PublicMemorySnapshot, PublicSessionRow,
    RecallOutcomeEntry, RecallOutcomeRow, SourceChange, SourceChangeKind, SourceChangeMark,
    decode_message_scalars, scalar_for_part,
};
pub use text_projection::{ToolParts, text_for_message, text_for_part};
pub(crate) use tool_steps::ToolStepWrite;
pub use transfer::{TransferMark, TransferToolStep, TransferTurn};
pub use types::*;

/// Hash already loaded canonical messages with the existing summary source contract.
pub fn summary_source_hash(
    messages: &[ConversationMessageWithParts],
) -> Result<String, ConversationError> {
    codec::source_hash(messages)
}

use butler_platform::sqlite;
use std::cmp::Ordering;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

use rusqlite::Connection;
use tokio::sync::{Mutex as AsyncMutex, mpsc, oneshot};

const OPERATION_QUEUE_CAPACITY: usize = 64;

/// The conversation store file under the Butler data directory.
pub fn conversation_store_path(butler_data: &Path) -> PathBuf {
    butler_data.join("runtime/conversation-store.sqlite")
}

type ConversationResult<T> = Result<T, ConversationError>;
type DatabaseOperation = Box<dyn FnOnce(&mut Connection) + Send + 'static>;

/// Ids and timestamps of the conversation store.
pub trait ConversationIdentityClock: Send + Sync {
    /// A new id with `prefix`.
    fn id(&self, prefix: &'static str) -> String;
    /// The current time as an ISO timestamp.
    fn now_iso(&self) -> String;
}

/// The collation conversation ordering uses.
pub trait ConversationLocaleCollation: Send + Sync {
    /// Orders two strings.
    fn compare(&self, left: &str, right: &str) -> Ordering;
}

impl ConversationLocaleCollation for butler_core::locale::LocaleCollation {
    fn compare(&self, left: &str, right: &str) -> Ordering {
        butler_core::locale::LocaleCollation::compare(self, left, right)
    }
}

/// How to open the conversation store.
pub struct ConversationStoreConfig {
    pub path: PathBuf,
    pub identity_clock: Arc<dyn ConversationIdentityClock>,
    pub collation: Arc<dyn ConversationLocaleCollation>,
}

/// The canonical conversation store; every operation runs on its owner thread.
#[derive(Clone)]
pub struct AgentConversationStore {
    inner: Arc<StoreInner>,
}

struct StoreInner {
    lane: AsyncMutex<LaneState>,
    visible_history: history_window::VisibleWindows,
    identity_clock: Arc<dyn ConversationIdentityClock>,
    collation: Arc<dyn ConversationLocaleCollation>,
}

struct LaneState {
    sender: Option<mpsc::Sender<DatabaseOperation>>,
    thread: Option<JoinHandle<ConversationResult<()>>>,
    close_result: Option<ConversationResult<()>>,
    close_waiters: Vec<oneshot::Sender<ConversationResult<()>>>,
}

impl AgentConversationStore {
    /// Opens the store.
    pub async fn open(config: ConversationStoreConfig) -> ConversationResult<Self> {
        let (sender, receiver) = mpsc::channel(OPERATION_QUEUE_CAPACITY);
        let (initialized_tx, initialized_rx) = oneshot::channel();
        let path = config.path;
        let lane_clock = Arc::clone(&config.identity_clock);
        let thread = std::thread::Builder::new()
            .name("butler-conversation-sqlite".to_owned())
            .spawn(move || run_connection_lane(path, &lane_clock, receiver, initialized_tx))
            .map_err(|error| {
                ConversationError::new(
                    ConversationCode::ConversationThreadSpawnFailed,
                    error.to_string(),
                )
                .with_source(error)
            })?;
        match initialized_rx.await {
            Ok(Ok(())) => Ok(Self {
                inner: Arc::new(StoreInner {
                    lane: AsyncMutex::new(LaneState {
                        sender: Some(sender),
                        thread: Some(thread),
                        close_result: None,
                        close_waiters: Vec::new(),
                    }),
                    visible_history: Default::default(),
                    identity_clock: config.identity_clock,
                    collation: config.collation,
                }),
            }),
            Ok(Err(error)) => {
                join_failed_initialization(thread).await;
                Err(error)
            }
            Err(_) => {
                join_failed_initialization(thread).await;
                Err(ConversationError::new(
                    ConversationCode::ConversationInitializationLost,
                    "Conversation SQLite owner exited before initialization completed",
                ))
            }
        }
    }

    /// The store's id and time source.
    pub fn identity_clock(&self) -> &Arc<dyn ConversationIdentityClock> {
        &self.inner.identity_clock
    }

    pub(crate) fn collation(&self) -> &Arc<dyn ConversationLocaleCollation> {
        &self.inner.collation
    }

    async fn execute<T, F>(&self, operation: F) -> ConversationResult<T>
    where
        T: Send + 'static,
        F: FnOnce(&mut Connection) -> ConversationResult<T> + Send + 'static,
    {
        let (completion_tx, completion_rx) = oneshot::channel();
        let job: DatabaseOperation = Box::new(move |connection| {
            let before = connection.total_changes();
            let result = operation(connection);
            let synced = if connection.total_changes() == before {
                Ok(())
            } else {
                sqlite::sync_wal_index(connection).map_err(|error| {
                    ConversationError::new(ConversationCode::SqliteWalSyncFailed, error.to_string())
                        .with_source(error)
                })
            };
            let _ignored_cancelled_caller =
                completion_tx.send(result.and_then(|value| synced.map(|()| value)));
        });
        let lane = self.inner.lane.lock().await;
        let sender = lane.sender.as_ref().ok_or_else(|| {
            ConversationError::new(
                ConversationCode::ConversationClosed,
                "Conversation store is closing",
            )
        })?;
        let permit = sender.reserve().await.map_err(|source| {
            ConversationError::new(
                ConversationCode::ConversationClosed,
                "Conversation execution lane closed",
            )
            .with_source(source)
        })?;
        permit.send(job);
        drop(lane);
        completion_rx.await.map_err(|source| {
            ConversationError::new(
                ConversationCode::ConversationCompletionLost,
                "Conversation operation ended without completion",
            )
            .with_source(source)
        })?
    }

    /// Closes the store once; every caller receives the owner thread's result.
    pub async fn close(&self) -> ConversationResult<()> {
        let (waiter_tx, waiter_rx) = oneshot::channel();
        let mut lane = self.inner.lane.lock().await;
        if let Some(result) = &lane.close_result {
            return result.clone();
        }
        let thread = if lane.sender.take().is_some() {
            lane.thread.take()
        } else {
            None
        };
        if lane.thread.is_none() && thread.is_none() && lane.close_waiters.is_empty() {
            let error = ConversationError::new(
                ConversationCode::ConversationThreadMissing,
                "Conversation SQLite owner thread is unavailable",
            );
            lane.close_result = Some(Err(error.clone()));
            return Err(error);
        }
        lane.close_waiters.push(waiter_tx);
        drop(lane);
        if let Some(thread) = thread {
            let inner = Arc::clone(&self.inner);
            // Detached on purpose: close waiters receive the join result, and the join
            // must finish even when the caller that started closing is cancelled.
            tokio::spawn(async move {
                let result = join_owner_thread(thread).await;
                let mut lane = inner.lane.lock().await;
                lane.close_result = Some(result.clone());
                let waiters = std::mem::take(&mut lane.close_waiters);
                drop(lane);
                for waiter in waiters {
                    let _ignored_cancelled_closer = waiter.send(result.clone());
                }
            });
        }
        waiter_rx.await.map_err(|source| {
            ConversationError::new(
                ConversationCode::ConversationCloseCompletionLost,
                "Conversation close ended without completion",
            )
            .with_source(source)
        })?
    }
}

impl Drop for StoreInner {
    fn drop(&mut self) {
        if let Ok(mut lane) = self.lane.try_lock() {
            lane.sender.take();
            lane.thread.take();
        }
    }
}

fn run_connection_lane(
    path: PathBuf,
    clock: &Arc<dyn ConversationIdentityClock>,
    mut receiver: mpsc::Receiver<DatabaseOperation>,
    initialized: oneshot::Sender<ConversationResult<()>>,
) -> ConversationResult<()> {
    let (mut connection, checkpoint) = match open_connection(path, clock.as_ref()) {
        Ok(value) => value,
        Err(error) => {
            let _ignored_closed_opener = initialized.send(Err(error.clone()));
            return Err(error);
        }
    };
    sqlite::sync_wal_index(&connection).map_err(|error| {
        ConversationError::new(ConversationCode::SqliteWalSyncFailed, error.to_string())
            .with_source(error)
    })?;
    if initialized.send(Ok(())).is_err() {
        return close_checkpoint(checkpoint);
    }
    while let Some(operation) = receiver.blocking_recv() {
        if let Some(checkpoint) = &checkpoint {
            checkpoint.lane_busy();
        }
        operation(&mut connection);
        if receiver.is_empty()
            && let Some(checkpoint) = &checkpoint
        {
            checkpoint.lane_idle();
        }
    }
    let checkpoint = close_checkpoint(checkpoint);
    if !connection.is_autocommit() {
        return Err(ConversationError::new(
            ConversationCode::ConversationTransactionOpenAtClose,
            "Conversation transaction remained open at close",
        ));
    }
    // NORMAL commits are durable once the WAL is synced. Keep it for recovery
    // instead of copying and syncing the same pages again at final close.
    sqlite::sync_wal(&connection).map_err(|error| {
        ConversationError::new(ConversationCode::SqliteWalSyncFailed, error.to_string())
            .with_source(error)
    })?;
    connection
        .set_db_config(
            rusqlite::config::DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE,
            true,
        )
        .map_err(ConversationError::sqlite)?;
    connection
        .close()
        .map_err(|(_, error)| ConversationError::sqlite(error))?;
    checkpoint
}

fn open_connection(
    path: PathBuf,
    clock: &dyn ConversationIdentityClock,
) -> ConversationResult<(sqlite::Connection, Option<sqlite::CheckpointOwner>)> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|error| {
            ConversationError::new(
                ConversationCode::ConversationParentCreateFailed,
                error.to_string(),
            )
            .with_source(error)
        })?;
    }
    let mut connection = sqlite::open(path).map_err(ConversationError::sqlite)?;
    connection
        .busy_timeout(Duration::from_millis(5_000))
        .map_err(ConversationError::sqlite)?;
    let journal: String = connection
        .pragma_query_value(None, "journal_mode", |row| row.get(0))
        .map_err(ConversationError::sqlite)?;
    if journal != "wal" {
        connection
            .pragma_update(None, "journal_mode", "WAL")
            .map_err(ConversationError::sqlite)?;
    }
    connection
        .pragma_update(None, "synchronous", "NORMAL")
        .map_err(ConversationError::sqlite)?;
    connection
        .pragma_update(None, "foreign_keys", "ON")
        .map_err(ConversationError::sqlite)?;
    history_window::register_sql_functions(&connection)?;
    schema::ensure(&mut connection, clock)?;
    let checkpoint = sqlite::CheckpointOwner::start(&connection, "Conversation", None)
        .map_err(checkpoint_error)?;
    Ok((connection, checkpoint))
}

fn checkpoint_error(error: sqlite::CheckpointError) -> ConversationError {
    ConversationError::new(ConversationCode::SqliteWalSyncFailed, error.to_string())
        .with_source(error)
}

fn close_checkpoint(checkpoint: Option<sqlite::CheckpointOwner>) -> ConversationResult<()> {
    checkpoint
        .map_or(Ok(()), sqlite::CheckpointOwner::close)
        .map_err(checkpoint_error)
}

async fn join_failed_initialization(thread: JoinHandle<ConversationResult<()>>) {
    let _ignored_initialization_result = tokio::task::spawn_blocking(move || thread.join()).await;
}

/// Joins the SQLite owner thread off the async runtime; a panic is reported
/// with its own code (the payload is not an error).
async fn join_owner_thread(
    thread: std::thread::JoinHandle<ConversationResult<()>>,
) -> ConversationResult<()> {
    let joined = tokio::task::spawn_blocking(move || thread.join())
        .await
        .map_err(|error| {
            ConversationError::new(ConversationCode::ConversationJoinFailed, error.to_string())
                .with_source(error)
        })?;
    joined.map_err(|_panic_payload| {
        ConversationError::new(
            ConversationCode::ConversationThreadPanicked,
            "Conversation SQLite owner thread panicked",
        )
    })?
}
