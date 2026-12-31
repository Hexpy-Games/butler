//! Canonical Conversation source preparation before graph registration.

mod context;
mod hydration;
mod identity;
mod inventory;
mod planner;
mod recall;
mod typed;
mod typed_plan;
mod types;

pub use context::read_prior_public_context;
pub use hydration::hydrate_conversation_source;
pub(in crate::cognition) use identity::{
    projection_hash as projection_hash_for_graph, recovered_parts_hash,
};
pub(in crate::cognition) use inventory::{
    CandidateKind, CoverageRead, EligibleSource, FaultScope, InventoryCandidate, InventoryCoverage,
    SourceFault, inventory_coverage, read_canonical_inventory,
    sync_needed as inventory_sync_needed, sync_step as inventory_sync_step,
};
pub(in crate::cognition) use planner::{assert_conversation_source_current, skips_turn_request};
pub use planner::{may_read_turn_message, prepare_conversation_source};
pub(in crate::cognition) use recall::{
    RecallSourceHydration, RecallSourceResolution, ResolvedRecallSource, hydrate_recall_sources,
    identity_binding_current,
};
pub use typed::{
    ExplicitMemoryUpdateInput, RememberedRule, RememberedRuleOwner, RememberedRuleReceipt,
    RememberedRuleTarget, RuleCommitObserver, TaskMemoryIngestionResult, fence_instruction_project,
    ingest_task_outcome_memory, list_chat_instructions, list_remembered_rules,
};
pub(in crate::cognition) use typed::{
    TypedMemoryLifecycle, TypedMemoryRecord, explicit_rule_bound, hydrate_typed_source,
    read_projection_record, read_typed_memory_lifecycle, read_typed_record,
};
pub(in crate::cognition) use typed_plan::{TypedPlan, TypedSpan, prepare as prepare_typed_source};
pub use types::{
    CognitionSourcePlan, CognitionSourceRow, ConversationSourceNotice, PreparedConversationSource,
};
