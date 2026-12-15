//! Source-equivalent retirement of an internal-control Conversation projection.

use std::sync::Arc;

use tokio_util::sync::CancellationToken;

use super::{Clock, ConversationRegistrationOutcome, RegisterConversationSourceInput};
use crate::cognition::generation_vectors::GenerationVectorStore;
use crate::cognition::graph::{GraphRepository, InternalSupersessionInput};
use crate::cognition::sources::projection_hash_for_graph;
use crate::cognition::{
    CognitionCode, CognitionError, CognitionPathEnvironment, CognitionResult,
    MemoryGenerationHandle, PreparedConversationSource, assert_mutation_authority,
    prepare_conversation_source,
};
use crate::coordination::{CognitionWriteCoordinator, CognitionWriteLease};
use butler_turn::conversation::{ConversationOriginKind, ConversationSourceReader};

pub(super) struct Input {
    pub environment: CognitionPathEnvironment,
    pub coordinator: Arc<CognitionWriteCoordinator>,
    pub clock: Clock,
    pub shutdown: CancellationToken,
    pub input: RegisterConversationSourceInput,
    pub handle: MemoryGenerationHandle,
    pub turn_id: String,
}

pub(super) async fn run(state: Input) -> CognitionResult<ConversationRegistrationOutcome> {
    let lock_path = state.environment.consolidation_lock(&state.input.data_root);
    let lease = super::acquire(
        &state.coordinator,
        lock_path.clone(),
        &state.input,
        &state.shutdown,
    )
    .await?;
    tokio::task::spawn_blocking(move || {
        let result = (|| {
            lease
                .assert_for_path(&lock_path)
                .map_err(CognitionError::from)?;
            assert_mutation_authority(
                &state.input.data_root,
                &state.environment,
                &state.input.target,
                &state.handle,
            )?;
            let path = state
                .handle
                .canonical_snapshot_path
                .clone()
                .unwrap_or_else(|| {
                    state
                        .handle
                        .source_root
                        .join("runtime/conversation-store.sqlite")
                });
            let canonical = ConversationSourceReader::open(&path).map_err(CognitionError::from)?;
            let result = supersede(&state, &canonical);
            canonical.close().map_err(CognitionError::from).and(result)
        })();
        if result.is_ok()
            && let Err(failure) = delete_retired(&state, &lease)
        {
            butler_core::diagnostic!(
                "[memory-internal-control] retired row cleanup {}",
                failure.code()
            );
        }
        let release = lease.release(result.is_ok()).map_err(CognitionError::from);
        release.and(result)
    })
    .await
    .map_err(super::join_error)?
}

fn supersede(
    state: &Input,
    canonical: &ConversationSourceReader,
) -> CognitionResult<ConversationRegistrationOutcome> {
    match prepare_conversation_source(canonical, state.input.notice.borrowed(), &(state.clock)())? {
        PreparedConversationSource::SupersedeInternalControl { turn_id }
            if turn_id == state.turn_id => {}
        _ => return Err(changed()),
    }
    let outcome = canonical
        .read_turn_outcome(&state.turn_id)
        .map_err(CognitionError::from)?
        .ok_or_else(changed)?;
    let request_id = outcome.request_message_id.as_deref().ok_or_else(changed)?;
    let request = canonical
        .read_message(request_id)
        .map_err(CognitionError::from)?
        .ok_or_else(changed)?;
    if request.message.session_id != outcome.session_id
        || request.message.turn_id.as_deref() != Some(&state.turn_id)
        || !matches!(
            request.message.origin_kind,
            ConversationOriginKind::InternalControl | ConversationOriginKind::Connector
        )
    {
        return Err(changed());
    }
    let mut internal_ids = vec![request_id.to_owned()];
    if let Some(assistant_id) = outcome.public_assistant_message_id.as_deref() {
        let assistant = canonical
            .read_message(assistant_id)
            .map_err(CognitionError::from)?;
        if assistant.is_some_and(|message| {
            matches!(
                message.message.origin_kind,
                ConversationOriginKind::InternalControl | ConversationOriginKind::Connector
            )
        }) {
            internal_ids.push(assistant_id.to_owned());
        }
    }
    let episode_id = episode_id(state)?;
    let mut graph = GraphRepository::open(&state.handle.graph_path)?;
    let ids = internal_ids.iter().map(String::as_str).collect::<Vec<_>>();
    let result = graph.ensure_schema(&(state.clock)()).and_then(|()| {
        graph.supersede_internal_projection(InternalSupersessionInput {
            episode_id: &episode_id,
            internal_control_message_ids: &ids,
        })
    });
    graph.close().and(result)?;
    Ok(ConversationRegistrationOutcome::InternalControlSuperseded)
}

fn episode_id(state: &Input) -> CognitionResult<String> {
    projection_hash_for_graph(&("canonical-conversation-turn", &state.turn_id))
}

/// Removes the superseded turn's vector rows under the lease that superseded it.
fn delete_retired(state: &Input, lease: &CognitionWriteLease) -> CognitionResult<()> {
    let keys = GraphRepository::open_readonly(&state.handle.graph_path)?
        .removable_keys_for_episodes(&[episode_id(state)?])?;
    if keys.is_empty() {
        return Ok(());
    }
    let store =
        GenerationVectorStore::new(state.input.data_root.clone(), state.environment.clone());
    tokio::runtime::Handle::current().block_on(store.delete_retired(
        lease,
        &state.input.target,
        &state.handle,
        &keys,
    ))
}

fn changed() -> CognitionError {
    CognitionError::new(CognitionCode::MemorySourceChanged, "memory_source_changed")
}
