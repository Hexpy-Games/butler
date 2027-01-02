//! Invoke the concrete domain owner; the caller owns occurrence and result journaling.

pub(super) mod file_observation;
mod handed_in;
pub(super) use handed_in::HandedIn;
mod link_targets;
mod mcp;
mod project;
mod publication;
mod steward;
pub(super) mod web;
pub(super) use web::web_provenance;
pub(super) mod change_gate;
mod work;
mod worker;
use butler_core::tool_protocol::ToolName;
pub(super) use publication::publish_work_result;

use serde_json::{Value, json};

use butler_core::json::JsonDocument;
use butler_runtime::capabilities::CapabilityInvocation;
use butler_turn::btcc::{BtccError, GuidedInvocation, ModelRoundToolCall, ToolExecutionError};

use super::GuidedTools;
use crate::host::GuidedWorkTools;
pub(super) use work::execute_work;

/// Runs `call` with its paths naming the places the OS reaches (see
/// `link_targets`), so access, approval and execution agree on the target.
pub(super) async fn execute(
    owner: &GuidedTools,
    invocation: GuidedInvocation<'_>,
    call: &ModelRoundToolCall,
    call_id: &str,
) -> Result<JsonDocument, ToolExecutionError> {
    if matches!(
        ToolName::parse(call.name.as_str()),
        Some(ToolName::ListOperationResults | ToolName::ReadOperationResults)
    ) {
        return read_operation_results(invocation, call).await;
    }
    let resolved = link_targets::resolve(owner, call)
        .await
        .map_err(ToolExecutionError::Integrity)?;
    let call = resolved.as_ref().unwrap_or(call);
    if super::browser::supports(&call.name) {
        return super::browser::execute(owner, &invocation, call, call_id).await;
    }
    if super::effect::routes_effect(&call.name) {
        return super::effect::execute(owner, invocation, call, call_id).await;
    }
    if call.name == ToolName::ProposePermissionRule {
        return super::permission_rule::execute(owner, call, call_id).await;
    }
    if super::direct_approval::supports(call) {
        return Box::pin(super::direct_approval::execute(
            owner, invocation, call, call_id,
        ))
        .await;
    }
    if web::supports(&call.name) {
        return web::execute(owner, invocation, call, call_id).await;
    }
    if matches!(
        ToolName::parse(call.name.as_str()),
        Some(ToolName::ToolSearch | ToolName::ToolDescribe | ToolName::ToolCall)
    ) {
        return Box::pin(super::discovery::execute(owner, invocation, call, call_id)).await;
    }
    if call.name == ToolName::CallMcpTool {
        return super::effect::execute(owner, invocation, call, call_id).await;
    }
    if super::monitoring::supports(&call.name) {
        return super::monitoring::execute(owner, call).await;
    }
    if call.name == ToolName::ReadProjectSource {
        return super::project_source::execute(owner, call).await;
    }
    if super::wallpaper::supports(&call.name) {
        return super::wallpaper::execute(owner, invocation, call, call_id).await;
    }
    if mcp::supports(&call.name) {
        return Box::pin(mcp::execute(owner, invocation, call)).await;
    }
    if call.name == ToolName::DelegateToSteward || call.name == ToolName::ReadPriorDelegation {
        return Box::pin(steward::execute(owner, invocation, call, call_id)).await;
    }
    if call.name == ToolName::ListAutomations {
        return list_automations(owner, call).await;
    }
    if call.name == ToolName::DelegateToWorker {
        return Box::pin(worker::execute(owner, invocation, call, call_id)).await;
    }
    if matches!(
        ToolName::parse(call.name.as_str()),
        Some(ToolName::SteerSteward | ToolName::SteerWorker)
    ) {
        return steward::steer(owner, invocation, call).await;
    }
    if call.name == ToolName::CancelSteward {
        return steward::cancel(owner, invocation, call).await;
    }
    if let Some(result) = state_tool(owner, call, call_id).await {
        return result;
    }
    effect_or_read(owner, invocation, call, call_id).await
}

async fn state_tool(
    owner: &GuidedTools,
    call: &ModelRoundToolCall,
    call_id: &str,
) -> Option<Result<JsonDocument, ToolExecutionError>> {
    if call.name == ToolName::WaitForWorker {
        let waiting = match owner
            .subsessions
            .should_wait_for_child(&owner.binding.source_session_id)
            .await
        {
            Ok(waiting) => waiting,
            Err(error) => return Some(Err(ToolExecutionError::Integrity(error))),
        };
        return Some(encoded(
            &json!({"ok":true,"status":if waiting{"waiting"}else{"no_active_worker"}}),
        ));
    }
    if GuidedWorkTools::is_work_tool(&call.name) {
        return Some(match execute_work(owner, call, call_id).await {
            Ok(value) => encoded(&value),
            Err(error) => Err(error),
        });
    }
    if matches!(
        ToolName::parse(call.name.as_str()),
        Some(
            ToolName::UpdateTodoList
                | ToolName::ListTodoList
                | ToolName::ListWorkStreams
                | ToolName::UpdateWorkStreamState
        )
    ) {
        let (read_outside, marks_read) = match owner
            .journal
            .stored_text_marks(owner.binding.turn_id.clone())
            .await
        {
            Ok(marks) => marks,
            Err(error) => return Some(Err(ToolExecutionError::Integrity(BtccError::from(error)))),
        };
        let result = owner
            .work_streams
            .execute(
                &call.name,
                crate::host::guided::work_streams::WorkStreamScope {
                    session_id: owner.binding.source_session_id.clone(),
                    origin_chat_id: None,
                    project_id: owner.binding.memory.project_id.clone(),
                    turn_id: owner.binding.turn_id.clone(),
                    read_outside,
                    marks_read,
                    outside: owner.taint() == butler_turn::btcc::TurnTaint::ConnectorEvent,
                },
                Value::Object(call.arguments.clone()),
            )
            .await
            .map_err(ToolExecutionError::Integrity);
        return Some(result.and_then(|value| encoded(&value)));
    }
    None
}

async fn effect_or_read(
    owner: &GuidedTools,
    invocation: GuidedInvocation<'_>,
    call: &ModelRoundToolCall,
    call_id: &str,
) -> Result<JsonDocument, ToolExecutionError> {
    if matches!(
        ToolName::parse(call.name.as_str()),
        Some(
            ToolName::RunCommand
                | ToolName::WriteFile
                | ToolName::EditFile
                | ToolName::BindSessionGitWorktree
                | ToolName::StartTopicConversation
                | ToolName::ManageConversationSessions
                | ToolName::RequestServiceRestart
                | ToolName::CreateAutomation
                | ToolName::UpdateAutomation
                | ToolName::DeleteAutomation
                | ToolName::RunDueAutomations
        )
    ) {
        return super::effect::execute(owner, invocation, call, call_id).await;
    }
    if crate::host::guided::project_tools::GuidedProjectTools::supports(&call.name) {
        return project::execute(owner, call).await;
    }
    if let Some(result) = domain_tool(owner, &invocation, call, call_id).await {
        return result;
    }
    let args = Value::Object(call.arguments.clone());
    if matches!(
        ToolName::parse(call.name.as_str()),
        Some(ToolName::ReadToolOutputArtifact | ToolName::ReadToolEvidenceArtifact)
    ) {
        return read_tool_artifact(owner, &call.name, args).await;
    }
    read_native(owner, call, call_id, args).await
}

async fn read_native(
    owner: &GuidedTools,
    call: &ModelRoundToolCall,
    call_id: &str,
    args: Value,
) -> Result<JsonDocument, ToolExecutionError> {
    let result = match call.name.as_str() {
        name if super::remote::reads_main(name) => {
            Ok(super::remote::ask_main(owner, call, call_id, args).await)
        }
        "list_conversation_sessions" => list_conversations(owner, args).await,
        "read_conversation_context" => owner
            .conversation_tools
            .read_context(owner.binding.memory.runtime_session_id.clone(), args)
            .await
            .map_err(|error| BtccError::relayed(error.code(), error.message())),
        "recall_memory" => owner
            .recall
            .recall_tool(
                owner.binding.memory.clone(),
                owner.binding.current_user_message.clone(),
                call_id.to_owned(),
                args,
            )
            .await
            .map_err(|error| BtccError::relayed(error.code(), error.message())),
        "query_memory" => owner
            .query
            .query(owner.binding.memory.clone(), args)
            .await
            .map_err(|error| BtccError::relayed(error.code(), error.message())),
        "read_conversation_session" => owner
            .conversations
            .read(owner.binding.memory.clone(), args)
            .await
            .map_err(|error| BtccError::relayed(error.code(), error.message())),
        "list_skills" | "load_skill" | "read_skill_file" => {
            file_capability(owner, call, &args, false, &[]).await
        }
        _ => {
            return Err(ToolExecutionError::Integrity(BtccError::relayed(
                "guided_tool_executor_missing",
                "Tool has no native executor",
            )));
        }
    };
    let mut result =
        result.unwrap_or_else(|error| super::message::tool_failure(&call.name, error.code()));
    if result.get("read_outside") == Some(&Value::Bool(true))
        && !owner
            .journal
            .stored_text_marks(owner.binding.turn_id.clone())
            .await
            .map_err(|error| ToolExecutionError::Integrity(BtccError::from(error)))?
            .1
        && let Some(object) = result.as_object_mut()
    {
        object.remove("read_outside");
    }
    encoded(&result)
}

async fn list_conversations(owner: &GuidedTools, args: Value) -> Result<Value, BtccError> {
    let listed = owner
        .conversation_tools
        .list(owner.binding.memory.clone(), args)
        .await
        .map_err(|error| BtccError::relayed(error.code(), error.message()))?;
    crate::host::conversation_running::mark_delegated_running(
        &owner.subsessions,
        &owner.binding.butler_data,
        listed,
    )
    .await
}

/// Saves a user skill; refused, like rule saves, when the turn cannot save without approval.
pub(super) async fn save_skill(
    owner: &GuidedTools,
    call: &ModelRoundToolCall,
) -> Result<JsonDocument, ToolExecutionError> {
    if !owner
        .access_mode()
        .allows_without_approval(butler_turn::btcc::ApprovalExemptAction::MemorySave)
    {
        return encoded(
            &json!({"ok":false,"error":{"code":"skill_save_read_only","message":"This Turn is read-only; no skill was saved."}}),
        );
    }
    let args = Value::Object(call.arguments.clone());
    let result = file_capability(owner, call, &args, false, &[]).await;
    encoded(&result.unwrap_or_else(|error| super::message::tool_failure(&call.name, error.code())))
}

async fn read_tool_artifact(
    owner: &GuidedTools,
    name: &str,
    args: Value,
) -> Result<JsonDocument, ToolExecutionError> {
    let result = if name == ToolName::ReadToolOutputArtifact {
        owner.tool_artifacts.read_output(args).await
    } else {
        owner.tool_artifacts.read_evidence(args).await
    };
    result.map_err(|error| {
        ToolExecutionError::Integrity(BtccError::relayed(error.code(), error.message()))
    })
}

async fn file_capability(
    owner: &GuidedTools,
    call: &ModelRoundToolCall,
    args: &Value,
    contained: bool,
    allowed_folders: &[std::path::PathBuf],
) -> Result<Value, BtccError> {
    owner
        .capabilities
        .invoke(
            &call.name,
            CapabilityInvocation {
                allowed_folders,
                contained,
                call: &json!({"arguments": args, "projectId": owner.binding.memory.project_id}),
                workspace_reference: owner.binding.workspace_reference.as_ref(),
                workspace_path: Some(&owner.binding.workspace_path),
                butler_data: &owner.binding.butler_data,
                protected_ledger_roots: &owner.binding.protected_ledger_roots,
                allowed_tools_and_effects: owner.binding.allowed_tools_and_effects.as_deref(),
                mutation_scope: owner.binding.mutation_scope.as_deref(),
                installation_root: owner.binding.installation_root.as_deref(),
            },
        )
        .await
        .map_err(|error| BtccError::relay(error.code(), error.code(), error))
}

/// The Turn's access mode as delegation requests name it.
fn access_mode(owner: &GuidedTools) -> String {
    owner.access_mode().as_str().into()
}

async fn list_automations(
    owner: &GuidedTools,
    call: &ModelRoundToolCall,
) -> Result<JsonDocument, ToolExecutionError> {
    let result = match crate::host::automation::client::ScheduleClient::active(&owner.app_endpoint)
    {
        Ok(client) => {
            client
                .tool(
                    &call.name,
                    call.arguments.clone(),
                    &owner.binding.source_session_id,
                    false,
                )
                .await
        }
        Err(error) => Err(error),
    };
    encoded(&result.unwrap_or_else(|error| {
        json!({"ok":false,"error":{
            "code":error.code(), "message":error.message(),
        }})
    }))
}

pub(super) fn encoded(value: &Value) -> Result<JsonDocument, ToolExecutionError> {
    JsonDocument::from_value(value).map_err(|error| {
        ToolExecutionError::Integrity(BtccError::relayed(
            "guided_tool_result_json",
            error.to_string(),
        ))
    })
}

pub(super) async fn domain_tool(
    owner: &GuidedTools,
    invocation: &GuidedInvocation<'_>,
    call: &ModelRoundToolCall,
    call_id: &str,
) -> Option<Result<JsonDocument, ToolExecutionError>> {
    if matches!(
        call.name.as_str(),
        "connector_fetch"
            | "connector_rule_list"
            | "connector_rule_remove"
            | "connector_rule_set"
            | "connector_triage"
    ) {
        let result = owner
            .mcp_client
            .connector_tool(
                call.name.clone(),
                Value::Object(call.arguments.clone()),
                owner.access_mode() == butler_turn::btcc::AccessMode::ReadOnly,
            )
            .await;
        return Some(encoded(
            &result.unwrap_or_else(|e| json!({"ok":false,"error":{"code":e.code}})),
        ));
    }
    if call.name == ToolName::EndQuietly {
        return Some(super::super::quiet_run::execute(owner, invocation.earlier_calls).await);
    }
    if super::documents::supports(&call.name) {
        return Some(super::documents::execute(owner, call, invocation).await);
    }
    if super::library::supports(&call.name) {
        return Some(super::library::execute(owner, call).await);
    }
    match call.name.as_str() {
        "generate_image" | "edit_image" => {
            Some(super::image_gen::execute(owner, *invocation, call, call_id).await)
        }
        "answer_blocks" => {
            Some(super::answer_blocks::execute(owner, call, call_id, invocation.progress).await)
        }
        "propose_plan" => Some(super::propose_plan::execute(owner, call)),
        "output_check" => Some(super::outputs::inspect(owner, invocation, call).await),
        "deliver_files" => Some(super::deliver::execute(owner, call).await),
        "background_command" => Some(super::background_command::execute(owner, call).await),
        "output_publish" => Some(super::outputs::publish(owner, invocation, call).await),
        "read_file" | "list_files" | "grep_files" => {
            Some(file_observation::execute(owner, call, call_id).await)
        }
        _ => None,
    }
}

/// Serves the exact operation-result reader tools from the turn's runtime.
async fn read_operation_results(
    invocation: GuidedInvocation<'_>,
    call: &ModelRoundToolCall,
) -> Result<butler_core::json::JsonDocument, ToolExecutionError> {
    let runtime = invocation.operation_results.ok_or_else(|| {
        ToolExecutionError::Integrity(BtccError::relayed(
            "operation_result_exact_read_unavailable",
            "operation_result_exact_read_unavailable",
        ))
    })?;
    let result = if call.name == ToolName::ListOperationResults {
        runtime.list_tool(&call.arguments).await
    } else {
        runtime.read_tool(&call.arguments).await
    };
    let value = match result {
        Ok(value) => value,
        // A fabricated/out-of-scope ref is a refused tool request, not corrupt runtime state.
        Err(error) if error.code() == "operation_result_missing_or_scope_mismatch" => {
            serde_json::json!({"ok":false,"error":error.code(),
                "next":"Use list_operation_results to obtain a reference in the current scope."})
        }
        Err(error) => return Err(ToolExecutionError::Integrity(error)),
    };
    butler_core::json::JsonDocument::from_value(&value).map_err(|error| {
        ToolExecutionError::Integrity(BtccError::relayed(
            "guided_tool_result_json",
            error.to_string(),
        ))
    })
}
