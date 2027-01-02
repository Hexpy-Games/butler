//! Work-bound persistent command dispatch. Effects owns admission and durable replay.

pub(super) mod authority;
mod automation;
mod contained;
mod conversation_sessions;
mod ledger;
mod ledger_input;
mod mcp;
mod observation;
mod outcome;
mod restart;
pub(super) mod runtime_work;
pub(super) mod session_folder;
mod session_worktree;
mod topic_conversation;
mod wallpaper;

pub(super) fn is_managed_project_ledger_effect(name: &str) -> bool {
    ledger_input::managed(name)
}

/// Host-managed effects routed before direct adapters, independently of their access kind.
pub(super) fn routes_effect(name: &str) -> bool {
    ledger_input::managed(name) || name == ToolName::SwitchFolder
}

use std::sync::Arc;

use butler_core::tool_protocol::ToolName;
use serde_json::{Value, json};

use crate::host::guided::command::CommandScope;
use butler_core::json::{JsonDocument, visit_raw_object};
use butler_turn::btcc::{
    AccessDecision, AccessMode, BtccError, CapabilityKind, EffectAccess, EffectAdapter,
    ExecuteEffect, FolderOffer, GuidedInvocation, ModelRoundToolCall, ToolExecutionError, WorkView,
};

use super::GuidedTools;
use super::dispatch::change_gate;
use contained::{Contained, contained_run};
use outcome::{contract_feedback, outcome_result};

pub(super) async fn execute(
    owner: &GuidedTools,
    invocation: GuidedInvocation<'_>,
    call: &ModelRoundToolCall,
    occurrence: &str,
) -> Result<JsonDocument, ToolExecutionError> {
    // A command that adds a worktree moves the session into it afterwards.
    let worktree_snapshot = if call.name == ToolName::RunCommand
        && session_folder::adds_worktree(
            call.arguments
                .get("command")
                .and_then(Value::as_str)
                .unwrap_or_default(),
        ) {
        match session_folder::command_directory(owner, &call.arguments) {
            Some(cwd) => session_folder::worktrees(owner, &cwd)
                .await
                .map(|before| (cwd, before)),
            None => None,
        }
    } else {
        None
    };
    let effect = Box::pin(execute_effect(owner, invocation, call, occurrence));
    let result = if call.name == ToolName::RunCommand {
        super::permission_mode::plan_command(owner, effect).await?
    } else {
        effect.await?
    };
    Ok(match worktree_snapshot {
        Some(snapshot) => {
            session_folder::follow_new_worktree(owner, &invocation, call, snapshot, result).await
        }
        None => result,
    })
}

async fn execute_effect(
    owner: &GuidedTools,
    invocation: GuidedInvocation<'_>,
    call: &ModelRoundToolCall,
    occurrence: &str,
) -> Result<JsonDocument, ToolExecutionError> {
    let mut scope = command_scope(owner, invocation.cancellation.clone());
    if call.name == ToolName::RunCommand {
        scope.attachments = command_attachments(owner).await?;
        match super::background_command::scope(owner, &call.arguments).await {
            Ok(background) => scope.background = background,
            Err(reason) => {
                return super::dispatch::encoded(&super::background_command::refusal(
                    reason,
                    super::background_command::delegated(invocation.turn),
                ));
            }
        }
    }
    if let Some(result) = observation::execute(owner, call, occurrence, &scope).await? {
        return Ok(result);
    }
    // One decision per call, from the exact requested targets. The adapters
    // re-check containment when the targets are touched.
    let kind = super::access::gated_kind(owner, call).await?;
    let access =
        super::access::decision_for_kind(owner, call, &Value::Object(call.arguments.clone()), kind)
            .await
            .map_err(ToolExecutionError::Integrity)?;
    if access.refused.is_some() {
        return ordinary(
            "folder_not_grantable",
            super::access::FOLDER_NOT_GRANTABLE,
            None,
        );
    }
    let (decision, fresh) = (access.decision, access.fresh_reason());
    if let Some(refusal) = admission_refusal(owner, call, (access.kind, decision)).await? {
        return Ok(refusal);
    }
    let work = owner
        .work
        .bound_work()
        .await
        .map_err(ToolExecutionError::Integrity)?
        .unwrap_or_else(|| runtime_work::untracked(owner));
    let contained = contained_run(owner, occurrence, &access);
    scope.target_scope = access.scope;
    let folder_offer = access.folder_offer();
    scope.allowed_folders = access.allowed_folders;
    for root in &contained.extra_write_roots {
        if !scope.allowed_folders.contains(root) {
            scope.allowed_folders.push(root.clone());
        }
    }
    scope.extra_write_roots = contained.extra_write_roots.clone();
    let unasked = decision == AccessDecision::Allow && !super::access::resumes(owner, occurrence);
    let prepared = prepare(owner, call, occurrence, (scope, contained, unasked), &work).await;
    let (target, input, adapter) = match prepared {
        Ok(prepared) => prepared,
        Err(PrepareError::NoAdapter) => {
            return ordinary(
                "guided_file_effect_unbound",
                "Unsupported workspace file effect",
                None,
            );
        }
        Err(PrepareError::Failed(error)) => return ordinary(error.code(), error.message(), None),
    };
    Box::pin(execute_prepared(
        owner,
        invocation,
        call,
        (occurrence, decision, fresh, folder_offer),
        work,
        (target, input, adapter),
    ))
    .await
}

/// Approval and journal dispatch share the prepared exact operation.
async fn execute_prepared(
    owner: &GuidedTools,
    invocation: GuidedInvocation<'_>,
    call: &ModelRoundToolCall,
    (occurrence, decision, fresh, folder_offer): (
        &str,
        AccessDecision,
        Option<&'static str>,
        Option<FolderOffer>,
    ),
    work: WorkView,
    prepared: (String, Value, Arc<dyn EffectAdapter>),
) -> Result<JsonDocument, ToolExecutionError> {
    let (target, input, adapter) = prepared;
    let resumes_authority = super::access::resumes(owner, occurrence);
    let approved =
        if matches!(decision, butler_turn::btcc::AccessDecision::Ask(_)) || resumes_authority {
            match authority::gate(
                owner,
                call,
                (occurrence, decision, fresh, folder_offer),
                &work,
                &target,
                &input,
                adapter.as_ref(),
            )
            .await?
            {
                authority::Gate::Return(result) => return Ok(result),
                authority::Gate::Execute(approved) => approved,
            }
        } else {
            None
        };
    let outcome = match owner
        .effects
        .execute(ExecuteEffect {
            work,
            access: EffectAccess::Full,
            occurrence_id: Some(occurrence.to_owned()),
            signal: invocation.cancellation.clone(),
            target: target.clone(),
            input,
            adapter: adapter.clone(),
        })
        .await
    {
        Ok(outcome) => outcome,
        Err(error) if super::feedback::solvable(error.code()) => {
            return contract_feedback(error.code(), error.message(), adapter.capability(), &target);
        }
        Err(error) => return Err(ToolExecutionError::Integrity(error.into())),
    };
    if let Some(approved) = approved
        && let Some(feedback) = authority::settle(owner, approved, &outcome).await?
    {
        return Ok(feedback);
    }
    outcome_result(outcome, adapter.capability(), &target)
}

pub(in crate::host::guided::tools) enum PrepareError {
    NoAdapter,
    Failed(BtccError),
}

/// The target, input and adapter of the persistent effect `call` asks for.
async fn prepare(
    owner: &GuidedTools,
    call: &ModelRoundToolCall,
    occurrence: &str,
    (scope, contained, unasked): (CommandScope<'_>, Contained, bool),
    work: &WorkView,
) -> Result<(String, Value, Arc<dyn EffectAdapter>), PrepareError> {
    if session_worktree::supports(&call.name) {
        session_worktree::prepare(owner, &call.arguments).map_err(PrepareError::Failed)
    } else if call.name == ToolName::SwitchFolder {
        session_folder::prepare(owner, &call.arguments)
            .await
            .map_err(PrepareError::Failed)
    } else if mcp::supports(&call.name) {
        mcp::prepare(owner, &call.arguments)
            .map(|prepared| (prepared.0, prepared.1, prepared.2))
            .map_err(PrepareError::Failed)
    } else if automation::supports(&call.name) {
        automation::prepare(owner, call, occurrence)
            .await
            .map_err(PrepareError::Failed)
    } else if topic_conversation::supports(&call.name) {
        topic_conversation::prepare(owner, call, occurrence).map_err(PrepareError::Failed)
    } else if conversation_sessions::supports(&call.name) {
        conversation_sessions::prepare(owner, call, occurrence, unasked)
            .await
            .map_err(PrepareError::Failed)
    } else if call.name == ToolName::RequestServiceRestart {
        restart::prepare(owner, &call.arguments).map_err(PrepareError::Failed)
    } else if wallpaper::supports(&call.name) {
        wallpaper::prepare(owner, call).map_err(PrepareError::Failed)
    } else if call.name == ToolName::RunCommand {
        owner
            .command
            .prepare_effect(
                &call.arguments,
                scope,
                contained.project_write,
                contained.roots_only,
            )
            .await
            .map(|prepared| (prepared.target, prepared.input, prepared.adapter))
            .map_err(PrepareError::Failed)
    } else if ledger_input::managed(&call.name) {
        ledger::prepare(owner, &call.name, &call.arguments)
            .await
            .map_err(PrepareError::Failed)
    } else {
        let contained_effects;
        let effects = if contained.files {
            contained_effects = owner.file_effects.contained(&scope.allowed_folders);
            &contained_effects
        } else {
            &owner.file_effects
        };
        match effects
            .prepare(
                &call.name,
                &Value::Object(call.arguments.clone()),
                work,
                occurrence,
                owner.effect_journal.as_ref(),
            )
            .await
        {
            Ok(Some(prepared)) => Ok((prepared.target, prepared.input, prepared.adapter)),
            Ok(None) => Err(PrepareError::NoAdapter),
            Err(error) => Err(PrepareError::Failed(error)),
        }
    }
}

fn denied_by_rule() -> Result<JsonDocument, ToolExecutionError> {
    ordinary(
        "denied_by_rule",
        "The user's permission rules block this command. Do not run it another way.",
        None,
    )
}

fn ordinary(
    code: &str,
    message: &str,
    status: Option<&str>,
) -> Result<JsonDocument, ToolExecutionError> {
    let mut value = json!({"ok":false,"error":{"code":code,"message":message}});
    if super::feedback::solvable(code) {
        value["error"]["recoverable"] = true.into();
        value["error"]["next_action"] = super::feedback::repair(code).into();
    }
    if let Some(status) = status {
        value["error"]["effect_status"] = status.into();
    }
    JsonDocument::from_value(&value).map_err(wire_error)
}

/// Append the small public receipt while forwarding each result value verbatim.
fn receipt_result(
    result: &JsonDocument,
    receipt: &Value,
) -> Result<JsonDocument, ToolExecutionError> {
    let receipt = butler_core::json::stringify(receipt).map_err(wire_error)?;
    let raw = result.as_str().trim_start();
    let encoded = if raw.starts_with('{') {
        let mut encoded = String::with_capacity(raw.len() + receipt.len() + 32);
        encoded.push('{');
        let mut replaced = false;
        visit_raw_object(raw, |key, value| {
            if encoded.len() > 1 {
                encoded.push(',');
            }
            encoded.push_str(key);
            encoded.push(':');
            if serde_json::from_str::<String>(key).ok().as_deref() == Some("effect_receipt") {
                encoded.push_str(&receipt);
                replaced = true;
            } else {
                encoded.push_str(value);
            }
            Ok(())
        })
        .map_err(wire_error)?;
        if !replaced {
            if encoded.len() > 1 {
                encoded.push(',');
            }
            encoded.push_str("\"effect_receipt\":");
            encoded.push_str(&receipt);
        }
        encoded.push('}');
        encoded
    } else {
        format!("{{\"ok\":true,\"result\":{raw},\"effect_receipt\":{receipt}}}")
    };
    JsonDocument::from_encoded(encoded).map_err(wire_error)
}

pub(super) fn wire_error(error: butler_core::json::JsonError) -> ToolExecutionError {
    ToolExecutionError::Integrity(
        BtccError::relayed("guided_tool_result_json", error.to_string()).with_source(error),
    )
}

/// Mode refusal and unattended attention are settled before preparing any effect.
async fn admission_refusal(
    owner: &GuidedTools,
    call: &ModelRoundToolCall,
    (kind, decision): (CapabilityKind, butler_turn::btcc::AccessDecision),
) -> Result<Option<JsonDocument>, ToolExecutionError> {
    if call.name == ToolName::RunCommand && change_gate::plan_mode_refuses_command(owner, kind) {
        return Err(change_gate::plan_mode_refusal());
    }
    if decision == butler_turn::btcc::AccessDecision::Deny(butler_turn::btcc::DenyReason::UserRule)
    {
        return denied_by_rule().map(Some);
    }
    if matches!(decision, butler_turn::btcc::AccessDecision::Deny(_)) && owner.unattended() {
        return super::turn_guard::unattended_denial(owner, call)
            .await
            .map(Some);
    }
    if decision == butler_turn::btcc::AccessDecision::Deny(butler_turn::btcc::DenyReason::ReadOnly)
    {
        return ordinary(
            "read_only",
            "This Turn has read-only access; no change was applied.",
            None,
        )
        .map(Some);
    }
    if call.name == ToolName::BindSessionGitWorktree
        && (matches!(decision, butler_turn::btcc::AccessDecision::Deny(_))
            || owner.binding.project_id.is_none())
    {
        return ordinary(
            "session_workspace_unavailable",
            "An explicit project Turn with full access is required.",
            None,
        )
        .map(Some);
    }
    if call.name == ToolName::RequestServiceRestart
        && matches!(decision, butler_turn::btcc::AccessDecision::Deny(_))
    {
        return ordinary(
            "restart_full_access_required",
            "A full-access App Turn is required to request a service restart.",
            None,
        )
        .map(Some);
    }
    Ok(None)
}

async fn command_attachments(owner: &GuidedTools) -> Result<Vec<String>, ToolExecutionError> {
    let data = owner.binding.butler_data.clone();
    let owner_session = owner.binding.owner_session_id.clone();
    let turn_ids = owner.binding.attachment_ids.clone();
    tokio::task::spawn_blocking(move || {
        super::super::attachment_files::readable(&data, &owner_session, &turn_ids)
    })
    .await
    .map_err(|error| {
        ToolExecutionError::Integrity(
            BtccError::relayed("scope_classification_failed", error.to_string()).with_source(error),
        )
    })
}

fn command_scope(
    owner: &GuidedTools,
    signal: tokio_util::sync::CancellationToken,
) -> CommandScope<'_> {
    CommandScope {
        attachments: Vec::new(),
        target_scope: butler_turn::btcc::TargetScope::NoTarget,
        allowed_folders: Vec::new(),
        extra_write_roots: Vec::new(),
        protected_roots: &owner.binding.protected_ledger_roots,
        workspace_reference: owner.binding.workspace_reference.as_ref(),
        workspace_path: &owner.binding.workspace_path,
        butler_data: &owner.binding.butler_data,
        execution: if owner.access_mode() == AccessMode::FullAccess {
            crate::host::guided::command::CommandExecution::Registered
        } else {
            crate::host::guided::command::CommandExecution::Sandboxed
        },
        contained_reads: false,
        abort: signal,
        allowed_tools_and_effects: owner.binding.allowed_tools_and_effects.as_deref(),
        installation_root: owner.binding.installation_root.as_deref(),
        deny_secret_reads: owner.access_mode() != AccessMode::FullAccess,
        background: None,
    }
}
