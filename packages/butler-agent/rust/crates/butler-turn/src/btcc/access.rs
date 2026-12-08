//! What each access mode lets a turn do without asking the user first.
//!
//! Ask-first asks before every effect, with exactly three exceptions the
//! owner granted (#236): saving first-conversation onboarding answers, saving
//! a memory, and analyzing an image the user attached. The exceptions are
//! keyed by the action a built-in tool performs, never by a tool category or
//! effect boundary, so an MCP tool (even one that analyzes images) still asks.

use butler_core::tool_protocol::ToolName;

use super::AccessMode;
use crate::workspace::StoredSessionBinding;

/// An action that ask-first access lets proceed without an approval.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ApprovalExemptAction {
    /// Saving the answers of the first-conversation onboarding (and reading
    /// back the profile they build).
    FirstConversationOnboarding,
    /// Saving a memory, or a skill (a saved instruction loaded only when needed).
    MemorySave,
    /// Analyzing an image the user attached to the current message.
    AttachedImageAnalysis,
    /// Filing, tagging or renaming saved Library items (reversible by another call).
    LibraryOrganize,
    /// Editing app-owned documents is reversible through version history.
    DocumentWrite,
}

impl ApprovalExemptAction {
    /// The exempt action the built-in tool `name` performs, if any.
    pub fn of_tool(name: &str) -> Option<Self> {
        match ToolName::parse(name)? {
            ToolName::UpdateOnboardingProfile | ToolName::SummarizeUserProfile => {
                Some(Self::FirstConversationOnboarding)
            }
            ToolName::UpdateExplicitMemory | ToolName::IngestTaskMemory | ToolName::SaveSkill => {
                Some(Self::MemorySave)
            }
            ToolName::AnalyzeAttachedImage => Some(Self::AttachedImageAnalysis),
            ToolName::DocumentCreate | ToolName::DocumentEdit => Some(Self::DocumentWrite),
            ToolName::LibraryOrganize => Some(Self::LibraryOrganize),
            _ => None,
        }
    }
}

impl AccessMode {
    /// Whether a turn with this access may perform `action` without asking:
    /// full access and ask-first may, read-only never does.
    pub fn allows_without_approval(&self, action: ApprovalExemptAction) -> bool {
        decide(
            self,
            AccessRequest {
                kind: CapabilityKind::Exempt(action),
                risk: super::ApprovalRisk::Medium,
                scope: TargetScope::NoTarget,
                taint: TurnTaint::Clean,
            },
        ) == AccessDecision::Allow
    }

    /// Whether a turn with this access may run the built-in tool `name`
    /// without asking because the tool performs an exempt action.
    pub fn exempts_tool(&self, name: &str) -> bool {
        ApprovalExemptAction::of_tool(name)
            .is_some_and(|action| self.allows_without_approval(action))
    }
}

/// The access mode a turn without execution controls (a schedule the model
/// created, a control request) runs with on `binding`: the binding's runtime
/// policy mode, else its metadata mode, else read-only. An App turn stores
/// its conversation's own mode there, never a per-message override (#237).
pub fn stored_binding_access_mode(binding: &StoredSessionBinding) -> AccessMode {
    let metadata = binding.metadata.as_ref();
    metadata
        .and_then(|fields| fields.get("runtimePolicy"))
        .and_then(|policy| policy.get("accessMode"))
        .filter(|value| !value.is_null())
        .or_else(|| metadata.and_then(|fields| fields.get("accessMode")))
        .and_then(|value| serde_json::from_value(value.clone()).ok())
        .unwrap_or(AccessMode::ReadOnly)
}

mod decision;
pub(super) mod rules;
mod web;
pub use web::{same_origin, types_text, web_read_carries_data, web_search_carries_data};
mod mode;
pub use decision::*;
#[cfg(test)]
mod tests;

/// The kind of a command its model labels read-only. The label is only a
/// claim: a host read sandbox enforces it; elsewhere only a command the
/// classifier proves read-only observes, and anything else is a change request.
fn labelled_read(arguments: &serde_json::Map<String, serde_json::Value>) -> CapabilityKind {
    let command = arguments
        .get("command")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("");
    if butler_platform::command_sandbox::approval_free_reads() {
        CapabilityKind::CommandObservation { sandboxed: true }
    } else if command_access_risk(command) == super::ApprovalRisk::Low {
        CapabilityKind::CommandObservation { sandboxed: false }
    } else {
        CapabilityKind::CommandMutation {
            sandbox: CommandSandbox::None,
        }
    }
}
