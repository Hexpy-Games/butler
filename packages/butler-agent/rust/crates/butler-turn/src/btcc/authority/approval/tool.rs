//! Tool-specific approval summaries.
use super::*;

pub(super) fn by_tool(facts: ApprovalFacts<'_>, tool: Option<ToolName>) -> AuthorityApproval {
    let (kind, target) = match tool {
        Some(ToolName::WriteFile | ToolName::EditFile) => return file_edits(facts),
        Some(ToolName::ReadFile | ToolName::ListFiles | ToolName::GrepFiles) => {
            return file_reads(facts);
        }
        Some(
            ToolName::DeleteAutomation | ToolName::CreateAutomation | ToolName::RunDueAutomations,
        ) => (
            ApprovalActionKind::ManageSchedule,
            ApprovalTargetKind::Schedule,
        ),
        Some(
            ToolName::ProjectLedgerCreate
            | ToolName::ProjectLedgerUpdate
            | ToolName::ProjectLedgerWorkUpdate
            | ToolName::ProjectLedgerWorkComplete
            | ToolName::CompleteProjectWork
            | ToolName::ProjectLedgerTaskUpdate
            | ToolName::ProjectLedgerTaskComplete
            | ToolName::ProjectLedgerAttemptStart
            | ToolName::ProjectLedgerAttemptSucceed
            | ToolName::ProjectLedgerAttemptFail,
        ) => (
            ApprovalActionKind::UpdateProject,
            ApprovalTargetKind::Project,
        ),
        _ => (ApprovalActionKind::Other, ApprovalTargetKind::Other),
    };
    single(kind, target, facts.target)
}
