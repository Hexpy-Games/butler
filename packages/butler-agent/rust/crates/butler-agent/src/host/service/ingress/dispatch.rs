//! Source queue claim -> binding -> BTCC -> outbound -> terminal claim.

use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::Arc,
};

use serde_json::json;

use super::{
    IngressDelivery, IngressPoll, action,
    bind::{self, Envelope},
};
use crate::host::service::restart_handoff::RestartHandoff;
use butler_gateway::gateway::{ClaimedInboundEvent, InboundQueue, QueuedInboundEvent};
use butler_models::{mcp_client::McpClient, models::ModelConfiguration};
#[cfg(feature = "e2e-fixtures")]
use butler_turn::btcc::pause_for_test;
use butler_turn::btcc::{Btcc, TurnOutcome, TurnOutcomeKind};
use butler_turn::workspace::SessionBindingStore;

/// The result summary of a stopped child turn; the result says who stopped it.
const CANCELLED_SUMMARY: &str = "Delegated work was stopped.";

struct Executed {
    delivered: usize,
    eligible_turn_id: Option<String>,
}

pub(super) struct DispatchDependencies {
    pub shutdown: tokio_util::sync::CancellationToken,
    pub queue: Arc<InboundQueue>,
    pub btcc: Btcc,
    pub bindings: SessionBindingStore,
    pub data_root: PathBuf,
    pub delivery: Arc<dyn IngressDelivery>,
    pub subsessions: Arc<butler_turn::btcc::SubsessionService>,
    pub background_commands: Arc<butler_runtime::background_commands::BackgroundCommands>,
    pub restart_handoff: Arc<RestartHandoff>,
    pub models: Arc<ModelConfiguration>,
    pub mcp: Arc<McpClient>,
}

pub(super) fn session_key(record: &QueuedInboundEvent) -> String {
    Envelope::from_record(record)
        .map(|envelope| {
            let base = envelope
                .routing_hints
                .as_ref()
                .and_then(|hints| hints.session_id.as_deref())
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_owned)
                .unwrap_or_else(|| {
                    let peer_kind = match envelope.peer.kind {
                        butler_turn::btcc::PeerKind::Dm => "dm",
                        butler_turn::btcc::PeerKind::Group => "group",
                        butler_turn::btcc::PeerKind::Thread => "thread",
                        butler_turn::btcc::PeerKind::Channel => "channel",
                    };
                    format!(
                        "{}:{}:{}:{}",
                        envelope.transport, envelope.account_id, peer_kind, envelope.peer.id
                    )
                });
            if envelope
                .control
                .as_ref()
                .and_then(|value| value.get("kind"))
                .and_then(serde_json::Value::as_str)
                == Some("cancel_turn")
            {
                let request = envelope
                    .control
                    .as_ref()
                    .and_then(|value| value.get("requestId"))
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("undefined");
                return format!("{base}:cancel:{request}");
            }
            base
        })
        .unwrap_or_else(|_| record.queue_id.clone())
}

pub(super) fn is_stop(record: &QueuedInboundEvent) -> bool {
    Envelope::from_record(record).is_ok_and(|envelope| {
        envelope
            .control
            .as_ref()
            .and_then(|control| control.get("kind"))
            .and_then(serde_json::Value::as_str)
            == Some("cancel_turn")
    })
}

pub(super) fn eligible_for_claim(
    record: &QueuedInboundEvent,
    waiting_sessions: &HashSet<String>,
    active_sessions: &HashSet<String>,
    batch_sessions: &mut HashSet<String>,
) -> bool {
    let session = session_key(record);
    let is_control = Envelope::from_record(record).is_ok_and(|envelope| envelope.control.is_some());
    if active_sessions.contains(&session)
        || (!is_control && waiting_sessions.contains(&session))
        || batch_sessions.contains(&session)
    {
        return false;
    }
    batch_sessions.insert(session)
}

mod trace;
pub(super) use trace::one;

async fn one_traced(item: ClaimedInboundEvent, deps: DispatchDependencies) -> IngressPoll {
    // Owner decision: a turn whose reply was already committed has it delivered
    // and nothing is re-run; any other crash-interrupted turn is not resumed
    // automatically, ends failed with retry available, and no tool effect runs
    // twice. A turn whose session was never bound runs (BTCC never started it).
    if let Some(poll) = committed::interruption_report(&item, &deps).await {
        return poll;
    }
    let DispatchDependencies {
        shutdown,
        queue,
        btcc,
        bindings,
        data_root,
        delivery,
        subsessions,
        background_commands,
        restart_handoff,
        models,
        mcp,
    } = deps;
    let result = execute(
        &item,
        (&btcc, &shutdown),
        &bindings,
        &data_root,
        delivery.as_ref(),
        (subsessions.as_ref(), &background_commands),
        (&models, &mcp),
    )
    .await;
    match result {
        Ok(executed) => handled(&item, executed, &queue, &restart_handoff).await,
        Err(error) => {
            if errors::defer_stop_persistence(&item, &queue, &error).await {
                return IngressPoll::default();
            }
            if !interrupted::cut_by_stop(&error) {
                tracing::error!(category = "turn", event = "turn.failed", error = %error, "Turn dispatch failed");
            }
            let subsessions = subsessions.as_ref();
            let poll = failed(
                &item,
                &error,
                &queue,
                &bindings,
                delivery.as_ref(),
                subsessions,
                &btcc,
            )
            .await;
            // Retryability depends on the settled queue, so invalidate after settlement.
            if let Ok(envelope) = Envelope::from_record(&item.record) {
                let _ = subsessions
                    .notify_execution_changed(&envelope.peer.id)
                    .await;
            }
            poll
        }
    }
}

/// Publish a truthful retryable failure after execution has unwound. BTCC's
/// flight and execution permit are released; no process replacement is needed.
async fn failed(
    item: &ClaimedInboundEvent,
    error: &super::IngressError,
    queue: &InboundQueue,
    bindings: &SessionBindingStore,
    delivery: &dyn IngressDelivery,
    subsessions: &butler_turn::btcc::SubsessionService,
    btcc: &Btcc,
) -> IngressPoll {
    #[cfg(feature = "e2e-fixtures")]
    if let Ok(envelope) = Envelope::from_record(&item.record) {
        pause_for_test("dispatch_failed", bind::routed_turn_id(&envelope)).await;
    }
    // BTCC supplies a stable code here, never the provider body or prompt.
    // Keep that cause observable when the outer queue error is generic.
    if error.code == "inbound_turn_interrupted"
        && error.message.len() <= 128
        && error
            .message
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
        && !interrupted::cut_by_stop(error)
    {
        let envelope = Envelope::from_record(&item.record).ok();
        let turn_id = envelope
            .as_ref()
            .map(bind::routed_turn_id)
            .unwrap_or("unknown");
        butler_core::diagnostic!(
            "[native-btcc] interrupted turn_id={turn_id} session_id={} capability=turn_execution code={} Turn interrupted; retry is available.",
            session_key(&item.record),
            error.message
        );
    }
    let mut item = item.clone();
    if committed::defer_failure(&mut item, error, queue, btcc).await {
        return IngressPoll::default();
    }
    let item = &item;
    if let Some(code) = rejected::safe_code(error) {
        return rejected::reject(item, queue, bindings, delivery, subsessions, code).await;
    }
    let status = if error.message == super::shutdown::INTERRUPTED {
        "shutdown-interrupted"
    } else if interrupted::replaced_once(&item.record) {
        "replacement-interrupted"
    } else {
        "runtime-interrupted"
    };
    let code = interrupted::child_end_code(item, error);
    if let Some(poll) = interrupted::settle_closing_child(
        item,
        queue,
        bindings,
        delivery,
        subsessions,
        status,
        code,
    )
    .await
    {
        return poll;
    }
    // The turn never started, so its report is unavailable: no second replacement.
    rejected::reject(item, queue, bindings, delivery, subsessions, error.code).await
}

/// Settles an executed item and hands a delivered final to restart handoff.
async fn handled(
    item: &ClaimedInboundEvent,
    executed: Executed,
    queue: &InboundQueue,
    restart_handoff: &RestartHandoff,
) -> IngressPoll {
    let completed = queue
        .complete_async(
            item.clone(),
            json!({
                "source":"gateway/btcc/btcc-inbound-dispatcher.ts","dispatchStatus":"handled",
                "handled":true,"delivered":executed.delivered,
            }),
        )
        .await;
    if !matches!(completed, Ok(true)) {
        return IngressPoll {
            interrupted: 1,
            ..Default::default()
        };
    }
    if let Some(turn_id) = executed.eligible_turn_id
        && let Err(error) = restart_handoff.after_final(&turn_id).await
    {
        butler_core::diagnostic!("[native-restart] handoff code={error}");
    }
    IngressPoll {
        handled: 1,
        delivered: executed.delivered,
        ..Default::default()
    }
}

async fn execute(
    item: &ClaimedInboundEvent,
    turn: (&Btcc, &tokio_util::sync::CancellationToken),
    bindings: &SessionBindingStore,
    data_root: &Path,
    delivery: &dyn IngressDelivery,
    (subsessions, jobs): (
        &butler_turn::btcc::SubsessionService,
        &butler_runtime::background_commands::BackgroundCommands,
    ),
    visual: (&ModelConfiguration, &McpClient),
) -> Result<Executed, super::IngressError> {
    let (btcc, shutdown) = turn;
    let envelope = Envelope::from_record(&item.record)?;
    let kind = envelope
        .control
        .as_ref()
        .and_then(|control| control.get("kind"))
        .and_then(serde_json::Value::as_str);
    let (binding, outcome) = match kind {
        None => match plain_turn::run(&envelope, turn, bindings, data_root, subsessions, visual)
            .await?
        {
            Some(ran) => ran,
            None => {
                return Ok(Executed {
                    delivered: 0,
                    eligible_turn_id: None,
                });
            }
        },
        Some("cancel_turn") => match cancel_turn::run(&envelope, btcc, bindings).await? {
            Some(stopped) => stopped,
            None => {
                return Ok(Executed {
                    delivered: 0,
                    eligible_turn_id: None,
                });
            }
        },
        Some("resume_turn") => {
            let binding = bind::existing_control_binding(&envelope, bindings).await?;
            let request = bind::control_request(&envelope, &binding)?;
            let outcome = super::shutdown::run(btcc, request, shutdown)
                .await
                .map_err(|error| errors::turn_error(&error))?;
            (binding, outcome)
        }
        Some(_) => {
            return Err(super::IngressError::new(
                "inbound_control_unsupported",
                "Unknown inbound control",
            ));
        }
    };
    let internal_subsession = matches!(
        binding.role,
        butler_turn::workspace::SessionRole::Worker | butler_turn::workspace::SessionRole::Steward
    );
    if internal_subsession {
        complete_subsession_child(
            (subsessions, jobs),
            &binding.session_id,
            bind::routed_turn_id(&envelope),
            &outcome,
        )
        .await?;
        return Ok(Executed {
            delivered: 0,
            eligible_turn_id: None,
        });
    }
    let actions = action::actions(item, &envelope, &binding, &outcome)?;
    let eligible = eligible_turn_id(&outcome);
    let (delivered, final_delivered) = deliver_actions(
        delivery,
        &binding.session_id,
        bind::routed_turn_id(&envelope),
        actions,
    )
    .await?;
    Ok(Executed {
        delivered,
        eligible_turn_id: final_delivered.then_some(eligible).flatten(),
    })
}

fn eligible_turn_id(outcome: &TurnOutcome) -> Option<String> {
    match &outcome.result {
        TurnOutcomeKind::Delivered(value) if value.runtime_failure.is_none() => {
            Some(value.turn_id.clone())
        }
        _ => None,
    }
}

async fn deliver_actions(
    delivery: &dyn IngressDelivery,
    session_id: &str,
    turn_id: &str,
    actions: Vec<serde_json::Value>,
) -> Result<(usize, bool), super::IngressError> {
    #[cfg(feature = "e2e-fixtures")]
    pause_for_test("app_delivery", turn_id).await;
    #[cfg(not(feature = "e2e-fixtures"))]
    let _ = turn_id;
    let mut delivered = 0;
    let mut final_delivered = false;
    for action in actions {
        let final_action = action
            .pointer("/metadata/kind")
            .and_then(serde_json::Value::as_str)
            == Some("final_result");
        if !trace::deliver(delivery, session_id, action).await? {
            return Err(super::IngressError::new(
                "inbound_delivery_interrupted",
                "App result delivery unavailable",
            ));
        }
        delivered += 1;
        final_delivered |= final_action;
    }
    Ok((delivered, final_delivered))
}

async fn complete_subsession_child(
    (subsessions, jobs): (
        &butler_turn::btcc::SubsessionService,
        &butler_runtime::background_commands::BackgroundCommands,
    ),
    session_id: &str,
    turn_id: &str,
    outcome: &butler_turn::btcc::TurnOutcome,
) -> Result<(), super::IngressError> {
    // A subagent's background jobs end with its run.
    if !matches!(outcome.result, TurnOutcomeKind::Suspended { .. }) {
        jobs.stop_agent(session_id).await;
    }
    if matches!(
        outcome.result,
        TurnOutcomeKind::Cancelled { .. } | TurnOutcomeKind::AlreadyCancelled { .. }
    ) {
        return subsessions
            .complete_child(session_id, turn_id, "cancelled", CANCELLED_SUMMARY.into())
            .await
            .map_err(|error| {
                super::IngressError::new("subsession_result_commit_failed", error.code())
            });
    }
    let (content, failed, failure_code) = match &outcome.result {
        TurnOutcomeKind::Delivered(value) => (
            value.content.as_str(),
            value.runtime_failure.is_some()
                || value.execution_outcome == Some(butler_turn::btcc::ExecutionOutcome::Failed),
            value
                .runtime_failure
                .as_ref()
                .map(|failure| failure.code.as_str()),
        ),
        TurnOutcomeKind::AlreadyDelivered(value) => (
            value.content.as_str(),
            value.runtime_failure.is_some()
                || value.execution_outcome == Some(butler_turn::btcc::ExecutionOutcome::Failed),
            value
                .runtime_failure
                .as_ref()
                .map(|failure| failure.code.as_str()),
        ),
        TurnOutcomeKind::Suspended { .. } => {
            return subsessions
                .notify_execution_changed(session_id)
                .await
                .map_err(|error| {
                    super::IngressError::new("subsession_projection_changed_failed", error.code())
                });
        }
        _ => return Ok(()),
    };
    // Result delivery and Work disposition are independent. Keep unfinished
    // Work intact; only an explicit failure makes a delivered result fail.
    let status = if failed { "failed" } else { "success" };
    let completion = match failure_code {
        Some(code) => {
            subsessions
                .complete_failed_child(session_id, turn_id, code)
                .await
        }
        None => {
            subsessions
                .complete_child(session_id, turn_id, status, content.to_owned())
                .await
        }
    };
    completion
        .map_err(|error| super::IngressError::new("subsession_result_commit_failed", error.code()))
}

mod committed;
pub(in crate::host::service::ingress) use committed::recover_interrupted;
mod cancel_turn;
mod errors;
mod interrupted;
mod plain_turn;
mod rejected;

pub(super) fn needs_interruption_report(record: &QueuedInboundEvent) -> bool {
    interrupted::by_crash(record) || interrupted::replaced_once(record)
}
