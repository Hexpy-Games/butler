use std::path::PathBuf;

use butler_turn::btcc::{
    AccessDecision, AccessMode, CapabilityKind, CapabilityKind::CommandMutation, CommandSandbox,
    TargetScope,
};

use super::super::access::{ClassifiedAccess, FolderAsk};
use super::GuidedTools;

/// How an approval-free call outside full access runs: file effects re-check
/// project containment at use, and an Auto mutation runs in the
/// project-write sandbox when the decision allowed it because of that sandbox.
#[derive(Default)]
pub(super) struct Contained {
    pub(super) files: bool,
    pub(super) project_write: bool,
    pub(super) extra_write_roots: Vec<PathBuf>,
    /// Writable roots are exactly the granted folders this run touches; everything under them,
    /// the project included, is writable. The project is not added as its own root.
    pub(super) roots_only: bool,
}

pub(super) fn contained_run(
    owner: &GuidedTools,
    occurrence: &str,
    access: &ClassifiedAccess,
    kind: CapabilityKind,
) -> Contained {
    let mode = &owner.access_mode();
    let over_allow = access.folder_ask == FolderAsk::OverAllow;
    if !(access.decision == AccessDecision::Allow || over_allow) || *mode == AccessMode::FullAccess
    {
        return Contained::default();
    }
    // A folder grant runs its call contained to the grants it reaches, in every
    // asking mode, including the resumed run that saved the grant.
    if !access.granted_roots.is_empty() {
        let command = matches!(kind, CommandMutation { .. });
        return Contained {
            files: true,
            project_write: command,
            extra_write_roots: access.granted_roots.clone(),
            roots_only: true,
        };
    }
    if !over_allow && super::super::access::resumes(owner, occurrence) {
        return Contained::default();
    }
    let project_write = *mode == AccessMode::Auto
        && match kind {
            CommandMutation {
                sandbox: CommandSandbox::ProjectWrite | CommandSandbox::ProjectAndFolders,
            } if access.scope == TargetScope::ProjectFolder => true,
            CommandMutation {
                sandbox: CommandSandbox::ProjectAndFolders,
            } if access.scope == TargetScope::AllowedFolder => true,
            _ => false,
        };
    Contained {
        files: true,
        project_write,
        extra_write_roots: if project_write && access.scope == TargetScope::AllowedFolder {
            access.allowed_folders.clone()
        } else {
            Vec::new()
        },
        roots_only: false,
    }
}
