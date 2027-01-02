use super::{AccessMode, ApprovalExemptAction};
use butler_core::tool_protocol::ToolName;
use serde_json::{Map, Value};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CapabilityKind {
    Exempt(ApprovalExemptAction),
    InternalRead,
    WebRequest {
        carries_data: bool,
    },
    FileRead,
    CommandObservation {
        sandboxed: bool,
    },
    CommandMutation {
        sandbox: CommandSandbox,
    },
    ImageModelCall,
    Network,
    Connector,
    FileEdit,
    Schedule,
    ComputerSetup,
    /// Renaming, archiving, stopping or moving conversations.
    SessionChange,
    SessionDelete,
    SettingsWrite,
    ProjectRecord,
    CanonProposal,
    /// Durable lifecycle bookkeeping that also bootstraps its own Plan authority.
    WorkRecord,
    CrossConversation,
    ButlerOutput,
    DeliverFiles,
    FullOnly(FullOnlyAction),
    /// Moving the session's working folder; its scope says whether the
    /// target stays within the consented folder or its repository.
    FolderSwitch,
    OtherEffect,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommandSandbox {
    /// The user disabled containment, or its preference could not be read.
    Disabled,
    /// The call opted out with `sandbox: "none"`.
    Declined,
    /// Runs in the host's sandbox where it has one.
    Host,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FullOnlyAction {
    ServiceRestart,
    GitWorktree,
    MemoryForget,
}
pub use crate::workspace::TargetScope;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TurnTaint {
    Clean,
    External,
    /// The turn was admitted from an untrusted connector event, or from a step
    /// written from outside content.
    ConnectorEvent,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AccessRequest {
    pub kind: CapabilityKind,
    pub scope: TargetScope,
    pub taint: TurnTaint,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GrantUse {
    Honor,
    Ignore,
    /// A saved grant, or one given in this turn for the identical call.
    ThisTurn,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DenyReason {
    ReadOnly,
    FullAccessRequired,
    UserRule,
    Unsupported,
}
/// What the model reads when plan mode refuses a call.
pub const PLAN_MODE_REFUSAL: &str = "Plan mode is on, so this call was not run: it could change something. Do not try another way; if the request needs it, make it a step of your proposal.";
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccessDecision {
    Allow,
    Ask(GrantUse),
    Deny(DenyReason),
}

impl AccessDecision {
    /// Whether a saved grant may answer this decision.
    pub fn honors_grants(self) -> bool {
        matches!(self, Self::Ask(GrantUse::Honor | GrantUse::ThisTurn))
    }
}

/// The one access decision (spec-permission-tiers §1.2). Pure and O(1).
///
/// Auto ("ask only for risky actions") extends Ask first: project edits,
/// project-sandboxed commands and Butler's own ledger records run without a
/// card. Network and connector calls always ask. Outside content does not cancel
/// a saved grant; it makes network commands and web requests that carry data ask
/// when nothing covers them, and an identical call allowed in the turn is not asked again.
/// Ask always (모두 확인) skips a card only where the user made a rule: an allowed folder here, a prefix rule in `apply_allow`.
pub fn decide(mode: &AccessMode, request: AccessRequest) -> AccessDecision {
    use AccessDecision::{Allow, Ask, Deny};
    use CapabilityKind::{
        ButlerOutput, CommandMutation, CommandObservation, ComputerSetup, Connector, DeliverFiles,
        Exempt, FileEdit, FileRead, FolderSwitch, FullOnly, InternalRead, Network, ProjectRecord,
        WorkRecord,
    };
    if request.taint == TurnTaint::ConnectorEvent
        && (request.kind.can_send_outside() || request.kind.persists_beyond_turn())
    {
        return if *mode == AccessMode::ReadOnly {
            Deny(DenyReason::ReadOnly)
        } else if *mode != AccessMode::FullAccess && matches!(request.kind, FullOnly(_)) {
            Deny(DenyReason::FullAccessRequired)
        } else {
            Ask(GrantUse::Ignore)
        };
    }
    if tainted_delete(mode, request) {
        return Ask(GrantUse::Ignore);
    }
    if *mode == AccessMode::FullAccess {
        return Allow;
    }
    if let CapabilityKind::WebRequest { carries_data } = request.kind {
        return if request.taint == TurnTaint::Clean || !carries_data {
            Allow
        } else if *mode == AccessMode::ReadOnly {
            Deny(DenyReason::ReadOnly)
        } else {
            Ask(GrantUse::ThisTurn)
        };
    }
    if matches!(request.kind, FullOnly(_)) {
        return Deny(DenyReason::FullAccessRequired);
    }
    if *mode == AccessMode::ReadOnly {
        return if matches!(
            request.kind,
            InternalRead
                | WorkRecord
                | FileRead
                | DeliverFiles
                | CommandObservation { sandboxed: true }
        ) {
            Allow
        } else {
            Deny(DenyReason::ReadOnly)
        };
    }
    let project = request.scope == TargetScope::ProjectFolder;
    let in_scope = project || request.scope == TargetScope::AllowedFolder;
    let auto = *mode == AccessMode::Auto;
    let first = matches!(mode, AccessMode::Auto | AccessMode::AskExceptReads)
        || (*mode == AccessMode::AskAlways && request.scope == TargetScope::AllowedFolder);
    match request.kind {
        Exempt(_) | InternalRead | WorkRecord | ButlerOutput | DeliverFiles | ComputerSetup => {
            Allow
        }
        CapabilityKind::SessionChange => Allow,
        CommandMutation {
            sandbox: CommandSandbox::Disabled | CommandSandbox::Declined,
        } if auto => Ask(GrantUse::Honor),
        FileRead if first && (in_scope || request.scope == TargetScope::Attachment) => Allow,
        // A folder switch within the consented folder or its repository; ask always asks.
        FolderSwitch if project && *mode != AccessMode::AskAlways => Allow,
        // `first` already includes Auto.
        CommandObservation { .. } if first && in_scope => Allow,
        CommandMutation { .. } | FileEdit if auto && in_scope => Allow,
        CapabilityKind::CanonProposal if auto && request.taint == TurnTaint::Clean => Allow,
        CapabilityKind::CanonProposal if request.taint == TurnTaint::External => {
            Ask(GrantUse::Ignore)
        }
        CapabilityKind::ImageModelCall | ProjectRecord if auto => Allow,
        CapabilityKind::ImageModelCall => Ask(GrantUse::Ignore),
        Network | Connector if request.taint == TurnTaint::External => Ask(GrantUse::ThisTurn),
        _ => Ask(GrantUse::Honor),
    }
}
/// A delete is irreversible, and content read from outside may have asked for it.
fn tainted_delete(mode: &AccessMode, request: AccessRequest) -> bool {
    request.kind == CapabilityKind::SessionDelete
        && request.taint != TurnTaint::Clean
        && *mode != AccessMode::ReadOnly
}

/// Whether `decide` reads the target scope of `kind` under `mode`; callers
/// classify the filesystem only then.
pub fn needs_scope(mode: &AccessMode, kind: CapabilityKind) -> bool {
    let first = !matches!(mode, AccessMode::ReadOnly | AccessMode::FullAccess);
    match kind {
        CapabilityKind::FileRead => first,
        CapabilityKind::CommandObservation { .. }
        | CapabilityKind::CommandMutation { .. }
        | CapabilityKind::FolderSwitch => *mode != AccessMode::FullAccess,
        CapabilityKind::FileEdit => *mode == AccessMode::Auto,
        _ => false,
    }
}
impl CapabilityKind {
    /// Gate creation rather than propagating taint through every derived artifact
    /// forever (schedule runs, recalled memory, new conversations). That propagation
    /// is fragile; a card lets the user see the exact artifact before it exists.
    /// Documents are inert data read on demand, never instructions; Library
    /// organization lets briefs attach them. Connector classification rules are
    /// host-constrained and announced once with undo, so they also need no card.
    pub fn persists_beyond_turn(self) -> bool {
        match self {
            Self::Exempt(action) => match action {
                ApprovalExemptAction::FirstConversationOnboarding
                | ApprovalExemptAction::MemorySave => true,
                ApprovalExemptAction::AttachedImageAnalysis
                | ApprovalExemptAction::LibraryOrganize
                | ApprovalExemptAction::DocumentWrite => false,
            },
            Self::FileEdit
            | Self::Schedule
            | Self::ComputerSetup
            | Self::SessionChange
            | Self::SessionDelete
            | Self::SettingsWrite
            | Self::ProjectRecord
            | Self::CanonProposal
            | Self::WorkRecord
            | Self::CrossConversation
            | Self::ButlerOutput
            | Self::FolderSwitch
            | Self::FullOnly(FullOnlyAction::GitWorktree | FullOnlyAction::MemoryForget) => true,
            Self::InternalRead
            | Self::FileRead
            | Self::WebRequest { .. }
            | Self::CommandObservation { .. }
            | Self::CommandMutation { .. }
            | Self::ImageModelCall
            | Self::Network
            | Self::Connector
            | Self::DeliverFiles
            | Self::FullOnly(FullOnlyAction::ServiceRestart)
            | Self::OtherEffect => false,
        }
    }

    /// Commands and undeclared effects can send data too; containment does
    /// not establish that a command has no outward effect. Butler's own
    /// records, outputs and delivery to its user remain internal operations.
    fn can_send_outside(self) -> bool {
        matches!(
            self,
            Self::Exempt(ApprovalExemptAction::AttachedImageAnalysis)
                | Self::Connector
                | Self::Network
                | Self::ImageModelCall
                | Self::WebRequest { carries_data: true }
                | Self::CommandMutation { .. }
                | Self::CommandObservation { .. }
                | Self::OtherEffect
        )
    }

    /// Effects cannot inherit exemptions intended for other dispatch routes.
    pub fn gated_effect(self) -> Self {
        match self {
            Self::InternalRead
            | Self::WorkRecord
            | Self::Exempt(_)
            | Self::ButlerOutput
            | Self::DeliverFiles => Self::OtherEffect,
            kind => kind,
        }
    }
    pub fn of_call(name: &str, arguments: &Map<String, Value>, ledger_effect: bool) -> Self {
        use ToolName::{
            BindSessionGitWorktree, CallMcpTool, CreateAutomation, DeleteAutomation, EditFile,
            ForgetExplicitMemory, GrepFiles, ListFiles, OutputPublish, ReadFile,
            RequestServiceRestart, RunCommand, RunDueAutomations, SaveWallpaperModule,
            SetWallpaper, StartTopicConversation, SwitchFolder, UpdateAutomation, WriteFile,
        };
        let Some(tool) = ToolName::parse(name) else {
            return Self::OtherEffect;
        };
        if let Some(action) = ApprovalExemptAction::of_tool(name) {
            return Self::Exempt(action);
        }
        if name == ToolName::CanonPropose {
            return Self::CanonProposal;
        }
        if ledger_effect {
            return Self::ProjectRecord;
        }
        match tool {
            ToolName::WebRead | ToolName::BrowserRead => Self::WebRequest {
                carries_data: super::web_read_carries_data(
                    arguments.get("url").and_then(Value::as_str).unwrap_or(""),
                    false,
                ),
            },
            ToolName::WebSearch => Self::WebRequest {
                carries_data: super::web_search_carries_data(
                    arguments.get("query").and_then(Value::as_str).unwrap_or(""),
                ),
            },
            ForgetExplicitMemory => Self::FullOnly(FullOnlyAction::MemoryForget),
            RequestServiceRestart => Self::FullOnly(FullOnlyAction::ServiceRestart),
            BindSessionGitWorktree => Self::FullOnly(FullOnlyAction::GitWorktree),
            ReadFile | ListFiles | GrepFiles => Self::FileRead,
            RunCommand => run_command_kind(arguments),
            ToolName::GenerateImage | ToolName::EditImage => Self::ImageModelCall,
            CallMcpTool => Self::Connector,
            WriteFile | EditFile => Self::FileEdit,
            CreateAutomation | UpdateAutomation | DeleteAutomation | RunDueAutomations => {
                Self::Schedule
            }
            ToolName::ComputerAdd | ToolName::ComputerEdit | ToolName::ComputerRemove => {
                Self::ComputerSetup
            }
            SetWallpaper | SaveWallpaperModule | ToolName::ProposePermissionRule => {
                Self::SettingsWrite
            }
            StartTopicConversation => Self::CrossConversation,
            ToolName::ManageConversationSessions
                if arguments.get("action").and_then(Value::as_str) == Some("delete") =>
            {
                Self::SessionDelete
            }
            ToolName::ManageConversationSessions => Self::SessionChange,
            ToolName::ControlWork
                if arguments.get("action").and_then(Value::as_str) == Some("view_result") =>
            {
                Self::InternalRead
            }
            ToolName::ControlWork => Self::ProjectRecord,
            ToolName::StartWork
            | ToolName::ContinueWork
            | ToolName::ReplaceWorkPlan
            | ToolName::RecordWorkCheckpoint
            | ToolName::RecordWorkReview
            | ToolName::RecordWorkDisposition => Self::WorkRecord,
            OutputPublish => Self::ButlerOutput,
            ToolName::DeliverFiles => Self::DeliverFiles,
            SwitchFolder => Self::FolderSwitch,
            // Includes classification rules, whose host enforces action and read-only limits.
            _ => Self::InternalRead,
        }
    }
}

/// A command's kind from its structured `state_effect` and `sandbox`:
/// `sandbox: "none"` opts out of containment for any effect, so it asks.
fn run_command_kind(arguments: &Map<String, Value>) -> CapabilityKind {
    let declined = arguments.get("sandbox").and_then(Value::as_str) == Some("none");
    match arguments.get("state_effect").and_then(Value::as_str) {
        None | Some("read_only" | "validation" | "mutation" | "remote_observation") if declined => {
            CapabilityKind::CommandMutation {
                sandbox: CommandSandbox::Declined,
            }
        }
        None | Some("read_only" | "validation") => super::labelled_read(),
        Some("mutation" | "remote_observation") => CapabilityKind::CommandMutation {
            sandbox: CommandSandbox::Host,
        },
        _ => CapabilityKind::OtherEffect,
    }
}
