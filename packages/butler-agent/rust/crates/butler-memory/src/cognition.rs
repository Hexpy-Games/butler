//! Cognition: extraction of memories from conversations into the memory graph
//! (SQLite) and vectors (LanceDB), recall for turn context, consolidation, and
//! the serving memory generation.

use std::{future::Future, pin::Pin};

mod briefing;
mod completion;
mod configured_cycle;
mod consolidation;
mod sealed;
pub use sealed::{
    SealedText, read_sealed_text, reseal_plain, vault_active, vault_locked, write_sealed_text,
};
mod standing;
pub(crate) use standing::legacy_capsule_path;
pub use standing::{
    Batch as StandingBatch, MAX_BYTES as STANDING_MAX_BYTES, Page as StandingPage,
    Pass as StandingPass, Sheet as StandingSheet, Start as StandingStart, batch as standing_batch,
    discard as discard_standing, discard_stale as discard_stale_standing, fit as standing_fit,
    projects as standing_projects, prompt as standing_prompt, prune as prune_standing,
    shorten_prompt as standing_shorten_prompt, start as standing_start, write as write_standing,
};
mod continuity;
pub use continuity::{
    HEADER as CONTINUITY_HEADER, INSTRUCTIONS as CONTINUITY_INSTRUCTIONS,
    Summary as ContinuitySummary, prompt as continuity_prompt, read as read_continuity,
    remove as remove_continuity, write as write_continuity,
};
mod continuity_recovery;
mod deletions;
pub use deletions::{UnfinishedDeletions, Work};
mod embedding;
mod embedding_port;
mod error;
mod exact_query;
mod extraction;
mod feedback;
mod file_state;
pub(crate) mod generation;
mod generation_vectors;
pub use generation_vectors::{requeue_vectors, vectors_pending_since};
mod graph;
mod lance_maintenance;
mod lance_store;
mod lexical;
mod mcp_graph;
mod memory_health;
mod memory_recall;
mod mutable_paths;
mod paths;
mod patterns;
mod suggestions;
pub use patterns::{
    PatternError, PatternEvent, PatternExtractionService, PatternFuture, PatternInput,
    PatternInputSource, PatternRepository,
};
mod prompt;
mod recall;
mod registration;
mod source_reader;
mod source_reference;
mod sources;
mod vector_optimize;
mod windows;
pub use source_reader::MemorySourceReader;

pub use briefing::{
    BriefingContextFuture, BriefingGenerationCode, BriefingGenerationError,
    BriefingGenerationService, BriefingInputFuture, BriefingInputSnapshot, BriefingInputSource,
    BriefingPersona, BriefingProjectSignal, BriefingSettings,
};
pub use briefing::{
    BriefingScope, BriefingSource, BriefingSuggestion, BriefingTitleVariants, NewChatBriefing,
    latest_completed_briefing_run_id, read_new_chat_briefing,
};
pub use completion::{
    CompletionNotice, CompletionPublisher, FileState, MemorySyncConsumer, MemorySyncPoll,
    TypedMemorySourceNotice, signal_memory_work,
};
pub use configured_cycle::{
    ConfiguredCycleOptions, ConfiguredCycleResult, ConfiguredCycleService, ConfiguredPhase,
    ConfiguredPhaseExecutor, ConfiguredPhaseFuture, append_cycle_event, prune_cycle_logs,
};
pub use consolidation::{
    CycleEventSink, CycleService, CycleStatus, Phase, PhaseError, PhaseExecutor, RateBudget,
    RunCycle,
};
pub use continuity_recovery::{
    ContinuityRecoveryAction, ContinuityRecoveryManifestView, ContinuityRecoveryService,
};
pub use embedding::{EmbeddingEngine, EmbeddingIdentity, EmbeddingResult, Tokenization};
pub use embedding_port::{
    CognitionEmbeddingPort, EmbeddingFuture, EmbeddingMode, EmbeddingReadyFuture, EmbeddingRequest,
    EmbeddingRequestClass, WorkerOperation, WorkerRequest, WorkerResponse, WorkerResult,
};
pub use error::{CognitionCode, CognitionError, CognitionResult};
pub use exact_query::ExactMemoryQuery;
pub use extraction::{CandidateSearchInput, CognitionVectorSearch, VectorSearchFuture};
pub use feedback::{
    Applied, CountsFile, Evidence, Experiment, FeedbackStore, FixEntry, FixList, Lesson,
    LessonEvent, LessonFile, LineRef, NightCount, Sealing, WorkCounts, WorkFailure, WorkRecord,
    apply_edit_list, delivered_text, owner_delete, owner_export, owner_view, purge_feedback,
    scope_key, wipe_feedback, wipe_set_aside, work_record_id,
};
pub use generation::{
    AcceptanceBinding, ActiveDescriptor, CanonicalSnapshot, EmbeddingSlot, FreshMemoryGeneration,
    GenerationEmbedding, GenerationFormat, GenerationManifest, GenerationReadiness,
    GenerationState, InitializationOrigin, MemoryGenerationHandle, MemoryGenerationTarget,
    ProjectionMode, SemanticCounts, StageCounts, active_memory_descriptor_exists,
    advance_rebuild_cache, assert_mutation_authority, bind_native_embedding_identity,
    initialize_empty_memory_generation, prepare_fresh_memory_generation, purge_conversations,
    resolve_active_generation, resolve_generation, rewrite_graphs,
};
pub use generation_vectors::GenerationVectorAdapter;
pub use graph::{GRAPH_BUSY_TIMEOUT, GraphProgress, JobOutcome, StageState, StageStatus};
pub use mcp_graph::read_mcp_graph;
pub use memory_health::{MemoryHealthReport, MemoryHealthService};
pub use memory_recall::{
    ConfiguredRecallJudge, RecallJudgeCandidate, RecallJudgeFuture, RecallJudgeModelFuture,
    RecallJudgeModelSource, RecallJudgePort, RecallJudgeResult, RecallJudgeUnavailable,
};
pub use memory_recall::{MemoryRecall, RecallVectorFuture, RecallVectorPort};
pub use memory_recall::{RecallMetric, RecallMetricSink};
pub use mutable_paths::ensure_data_authority;
pub use paths::{CognitionPathEnvironment, explicit_memory_rules_root};
pub use prompt::{CapsulePresence, CognitionPromptReader};
pub(crate) use recall::RecallRequest;
pub use registration::RegisterTypedSourceInput;
pub use registration::{
    CognitionConversationSourceNotice, CognitionRegistrationService, ConsumeTypedLifecycleInput,
    ConversationRegistrationOutcome, RegisterConversationSourceInput,
};
pub(crate) use source_reference::MemorySourceReference;
pub(in crate::cognition) use sources::assert_conversation_source_current;

pub use sources::{
    CognitionSourcePlan, CognitionSourceRow, ConversationSourceNotice, ExplicitMemoryUpdateInput,
    PreparedConversationSource, RememberedRule, RememberedRuleOwner, RememberedRuleReceipt,
    RememberedRuleTarget, RuleCommitObserver, TaskMemoryIngestionResult, fence_instruction_project,
    hydrate_conversation_source, ingest_task_outcome_memory, list_chat_instructions,
    list_remembered_rules, may_read_turn_message, prepare_conversation_source,
    read_prior_public_context,
};
pub use vector_optimize::{VectorOptimizeOutcome, VectorOptimizeService};
pub(crate) use windows::{
    MEMORY_SOURCE_WINDOW_BYTES, grapheme_byte_boundaries, split_historical_source_spans,
};

pub(crate) type PhaseExecutionFuture<'a> = Pin<
    Box<
        dyn Future<Output = Result<serde_json::Map<String, serde_json::Value>, PhaseError>>
            + Send
            + 'a,
    >,
>;

mod admission;

pub(crate) use generation::MEMORY_EXTRACTION_RULES_VERSION;
pub(crate) use generation::pins::pinned as generation_reader_pinned;
pub use generation::reset::{ResetResult, reextract::ReextractOutcome};
pub(crate) use generation::reset::{
    begin as begin_conversation_reset, receipt as reset_receipt,
    reextract::{
        preparing as reextract_preparing, progress as reextract_progress,
        run as reextract_conversations,
    },
    run as reset_conversations, save_leased as save_reset_receipt,
};
