#![allow(clippy::unwrap_used, reason = "security boundary assertions")]
mod classification;
mod web;
use super::*;
use AccessDecision::{Allow, Ask, Deny};
use AccessMode::{AskAlways, AskExceptReads, Auto, FullAccess, ReadOnly};
use CapabilityKind::{
    ButlerOutput, CommandMutation, CommandObservation, Connector, CrossConversation, DeliverFiles,
    Exempt, FileEdit, FileRead, FolderSwitch, FullOnly, InternalRead, Network, OtherEffect,
    ProjectRecord, Schedule, SettingsWrite, WebRequest,
};
use TargetScope::{AllowedFolder, Attachment, NoTarget, Outside, ProjectFolder, Protected};
use butler_core::tool_protocol::ToolName;

// Independent owner cells; None is a wildcard, not an implementation branch.
const ALLOW: &[(AccessMode, CapabilityKind, Option<TargetScope>)] = &[
    (ReadOnly, InternalRead, None),
    (ReadOnly, FileRead, None),
    (ReadOnly, DeliverFiles, None),
    (ReadOnly, CommandObservation { sandboxed: true }, None),
    (AskAlways, InternalRead, None),
    (AskAlways, ButlerOutput, None),
    (AskAlways, DeliverFiles, None),
    // Ask always: an allowed folder (a user rule) grants what Ask first grants there.
    (AskAlways, FileRead, Some(AllowedFolder)),
    (
        AskAlways,
        CommandObservation { sandboxed: true },
        Some(AllowedFolder),
    ),
    (
        AskAlways,
        CommandObservation { sandboxed: false },
        Some(AllowedFolder),
    ),
    (AskExceptReads, InternalRead, None),
    (AskExceptReads, ButlerOutput, None),
    (AskExceptReads, DeliverFiles, None),
    (AskExceptReads, FileRead, Some(ProjectFolder)),
    (AskExceptReads, FileRead, Some(Attachment)),
    (
        AskExceptReads,
        CommandObservation { sandboxed: true },
        Some(ProjectFolder),
    ),
    (
        AskExceptReads,
        CommandObservation { sandboxed: false },
        Some(ProjectFolder),
    ),
    // A folder switch within the consented folder or its repository.
    (AskExceptReads, FolderSwitch, Some(ProjectFolder)),
    (Auto, FolderSwitch, Some(ProjectFolder)),
    // Auto (알아서 진행): Ask first plus project edits, contained commands in
    // the project or a covering grant, and Butler's own ledger records.
    (Auto, InternalRead, None),
    (Auto, ButlerOutput, None),
    (Auto, DeliverFiles, None),
    (Auto, FileRead, Some(ProjectFolder)),
    (Auto, FileRead, Some(Attachment)),
    (
        Auto,
        CommandObservation { sandboxed: true },
        Some(ProjectFolder),
    ),
    (
        Auto,
        CommandObservation { sandboxed: false },
        Some(ProjectFolder),
    ),
    (
        Auto,
        CommandMutation {
            sandbox: CommandSandbox::None,
        },
        Some(ProjectFolder),
    ),
    (
        Auto,
        CommandMutation {
            sandbox: CommandSandbox::None,
        },
        Some(AllowedFolder),
    ),
    (
        Auto,
        CommandMutation {
            sandbox: CommandSandbox::ProjectWrite,
        },
        Some(ProjectFolder),
    ),
    (
        Auto,
        CommandMutation {
            sandbox: CommandSandbox::ProjectWrite,
        },
        Some(AllowedFolder),
    ),
    (
        Auto,
        CommandMutation {
            sandbox: CommandSandbox::ProjectAndFolders,
        },
        Some(ProjectFolder),
    ),
    (
        Auto,
        CommandMutation {
            sandbox: CommandSandbox::ProjectAndFolders,
        },
        Some(AllowedFolder),
    ),
    (Auto, FileEdit, Some(ProjectFolder)),
    (Auto, ProjectRecord, None),
];
const KINDS: &[CapabilityKind] = &[
    Exempt(ApprovalExemptAction::FirstConversationOnboarding),
    Exempt(ApprovalExemptAction::MemorySave),
    Exempt(ApprovalExemptAction::AttachedImageAnalysis),
    Exempt(ApprovalExemptAction::LibraryOrganize),
    Exempt(ApprovalExemptAction::DocumentWrite),
    InternalRead,
    WebRequest {
        carries_data: false,
    },
    WebRequest { carries_data: true },
    FileRead,
    CommandObservation { sandboxed: true },
    CommandObservation { sandboxed: false },
    CommandMutation {
        sandbox: CommandSandbox::None,
    },
    CommandMutation {
        sandbox: CommandSandbox::ProjectWrite,
    },
    CommandMutation {
        sandbox: CommandSandbox::ProjectAndFolders,
    },
    CommandMutation {
        sandbox: CommandSandbox::Declined,
    },
    Network,
    Connector,
    FileEdit,
    Schedule,
    SettingsWrite,
    ProjectRecord,
    CrossConversation,
    ButlerOutput,
    DeliverFiles,
    FullOnly(FullOnlyAction::ServiceRestart),
    FullOnly(FullOnlyAction::GitWorktree),
    FullOnly(FullOnlyAction::MemoryForget),
    FolderSwitch,
    OtherEffect,
];
fn expected(mode: &AccessMode, request: AccessRequest) -> AccessDecision {
    if *mode == FullAccess {
        return Allow;
    }
    if let WebRequest { carries_data } = request.kind {
        return match (mode, request.taint, carries_data) {
            (_, TurnTaint::Clean, _) | (_, _, false) => Allow,
            (ReadOnly, _, true) => Deny(DenyReason::ReadOnly),
            _ => Ask(GrantUse::Ignore),
        };
    }
    if [
        FullOnly(FullOnlyAction::ServiceRestart),
        FullOnly(FullOnlyAction::GitWorktree),
        FullOnly(FullOnlyAction::MemoryForget),
    ]
    .contains(&request.kind)
    {
        return Deny(DenyReason::FullAccessRequired);
    }
    if *mode != ReadOnly && matches!(request.kind, Exempt(_)) {
        return Allow;
    }
    if ALLOW.iter().any(|(m, k, s)| {
        m == mode
            && *k == request.kind
            && s.is_none_or(|s| {
                s == request.scope
                    || s == ProjectFolder
                        && request.scope == AllowedFolder
                        && !matches!(k, FolderSwitch | CommandMutation { .. })
            })
    }) {
        return Allow;
    }
    if *mode == ReadOnly {
        Deny(DenyReason::ReadOnly)
    } else if matches!(request.kind, Network | Connector) && request.taint == TurnTaint::External {
        // D5: after external content, standing permissions no longer apply.
        Ask(GrantUse::Ignore)
    } else {
        Ask(GrantUse::Honor)
    }
}
fn order(decision: AccessDecision) -> u8 {
    match decision {
        Deny(_) => 0,
        Ask(GrantUse::Ignore) => 1,
        Ask(GrantUse::Honor) => 2,
        Allow => 3,
    }
}
// test-category: security
#[test]
fn access_boundary_matches_the_owner_table() {
    classification::contained_read_rechecks_swapped_secret();
    rules::tests::rule_verdict_table();
    rules::tests::proposal_shape_table();
    rules::tests::allow_preserves_stronger_decisions();
    web::boundaries();
    assert_eq!(
        AccessMode::ALL.map(|mode| mode.as_str()),
        butler_core::tool_protocol::ACCESS_MODE_WIRE_NAMES,
    );
    for mode in AccessMode::ALL {
        for &kind in KINDS {
            for scope in [
                NoTarget,
                ProjectFolder,
                AllowedFolder,
                Attachment,
                Outside,
                Protected,
            ] {
                for taint in [TurnTaint::Clean, TurnTaint::External] {
                    let request = AccessRequest { kind, scope, taint };
                    assert_eq!(
                        decide(&mode, request),
                        expected(&mode, request),
                        "{mode:?} {request:?}"
                    );
                    if !needs_scope(&mode, kind) {
                        assert_eq!(
                            decide(&mode, request),
                            decide(
                                &mode,
                                AccessRequest {
                                    scope: NoTarget,
                                    ..request
                                }
                            )
                        );
                    }
                    let chain = [AskAlways, AskExceptReads, Auto, FullAccess]
                        .map(|m| order(decide(&m, request)));
                    assert!(chain.windows(2).all(|pair| pair[0] <= pair[1]));
                }
            }
        }
    }
    classification::boundaries();
    let contained = CommandMutation {
        sandbox: if butler_platform::command_sandbox::folder_write_available() {
            CommandSandbox::ProjectAndFolders
        } else if butler_platform::command_sandbox::project_write_available() {
            CommandSandbox::ProjectWrite
        } else {
            CommandSandbox::None
        },
    };
    for (args, kind) in [
        (
            serde_json::json!({}),
            CommandObservation {
                sandboxed: butler_platform::command_sandbox::approval_free_reads(),
            },
        ),
        (
            serde_json::json!({"state_effect":"remote_observation"}),
            contained,
        ),
        (serde_json::json!({"state_effect":"mutation"}), contained),
        (
            serde_json::json!({"state_effect":"mutation","sandbox":"none"}),
            CommandMutation {
                sandbox: CommandSandbox::Declined,
            },
        ),
    ] {
        assert_eq!(
            CapabilityKind::of_call("run_command", args.as_object().unwrap(), false),
            kind
        );
    }
    for name in [
        "run_command",
        "write_file",
        "edit_file",
        "bind_session_git_worktree",
        "start_topic_conversation",
        "request_service_restart",
        "create_automation",
        "update_automation",
        "delete_automation",
        "run_due_automations",
    ] {
        let kind = CapabilityKind::of_call(name, &serde_json::Map::new(), false);
        assert!(
            !matches!(kind, InternalRead | Exempt(_) | ButlerOutput),
            "{name}"
        );
    }
    for name in [
        "project_ledger_create",
        "project_ledger_update",
        "project_ledger_work_update",
        "project_ledger_task_update",
        "project_ledger_task_complete",
        "project_ledger_attempt_succeed",
        "project_ledger_attempt_fail",
    ] {
        assert_eq!(
            CapabilityKind::of_call(name, &serde_json::Map::new(), true),
            ProjectRecord
        );
    }
    for kind in [
        InternalRead,
        ButlerOutput,
        DeliverFiles,
        Exempt(ApprovalExemptAction::MemorySave),
    ] {
        assert_eq!(kind.gated_effect(), OtherEffect);
    }
    for spelling in [
        r"C:foo",
        r"C:\p\a.txt:s",
        r"C:\p\a.txt::$DATA",
        r"\\.\C:\p",
        r"\\?\GLOBALROOT\x",
        r"C:\p\a.",
        r"C:\p\a ",
        r"C:\p\NUL.txt",
        r"C:\p\PROGRA~1",
    ] {
        assert!(
            butler_platform::secure_fs::windows_ambiguous_spelling(spelling),
            "{spelling}"
        );
    }
    for spelling in [
        r"C:\p\a.txt",
        r"\\?\C:\p\a.txt",
        r"\\server\share\a",
        "/p/a.txt",
        r"C:\p\.hidden",
    ] {
        assert!(
            !butler_platform::secure_fs::windows_ambiguous_spelling(spelling),
            "{spelling}"
        );
    }
    // D7: the derived schedule default never widens a read-only choice and
    // never narrows full access; every asking default becomes Auto.
    for (conversation, schedule) in [
        (ReadOnly, ReadOnly),
        (AskAlways, Auto),
        (AskExceptReads, Auto),
        (Auto, Auto),
        (FullAccess, FullAccess),
    ] {
        assert_eq!(AccessMode::schedule_default_for(&conversation), schedule);
    }
    for mode in AccessMode::ALL {
        assert_eq!(AccessMode::parse(mode.as_str()), Some(mode.clone()));
        assert_eq!(
            serde_json::from_value::<AccessMode>(serde_json::json!(mode.as_str())).unwrap(),
            mode
        );
        for other in AccessMode::ALL {
            assert!(mode.clone().narrower(other.clone()).rank() <= other.rank());
        }
    }
}
