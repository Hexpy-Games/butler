use std::path::PathBuf;

use butler_turn::btcc::{
    AccessDecision, AccessMode, CapabilityKind::CommandMutation, CommandSandbox,
};

use super::super::access::{ClassifiedAccess, FolderAsk};
use super::GuidedTools;

/// How a call outside full access runs: file effects re-check project
/// containment at use, and every command runs in the write sandbox where the
/// host has one, approved or not.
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
) -> Contained {
    let mode = &owner.access_mode();
    if *mode == AccessMode::FullAccess {
        return Contained::default();
    }
    if let CommandMutation { sandbox } = access.kind {
        return command_run(owner, occurrence, access, sandbox);
    }
    let over_allow = access.folder_ask == FolderAsk::OverAllow;
    if !(access.decision == AccessDecision::Allow || over_allow) {
        return Contained::default();
    }
    // A folder grant runs its call contained to the grants it reaches, in every
    // asking mode, including the resumed run that saved the grant.
    if !access.granted_roots.is_empty() {
        return Contained {
            files: true,
            project_write: false,
            extra_write_roots: access.granted_roots.clone(),
            roots_only: true,
        };
    }
    if !over_allow && super::super::access::resumes(owner, occurrence) {
        return Contained::default();
    }
    Contained {
        files: true,
        ..Contained::default()
    }
}

/// An approval widens what a command may reach; it never removes
/// containment. `sandbox: "none"` and command isolation off run uncontained.
/// Writable: the project, the covering grants, and the approved offer when
/// the call resumes.
fn command_run(
    owner: &GuidedTools,
    occurrence: &str,
    access: &ClassifiedAccess,
    sandbox: CommandSandbox,
) -> Contained {
    if matches!(sandbox, CommandSandbox::Declined | CommandSandbox::Disabled) {
        return Contained::default();
    }
    let mut roots = access.granted_roots.clone();
    if super::super::access::resumes(owner, occurrence) {
        roots.extend(access.offer.iter().cloned());
    }
    // Project-only isolation cannot hold a command that reaches outside,
    // whether this approval or a saved permission lets it run.
    let contained = butler_platform::command_sandbox::folder_write_available()
        || butler_platform::command_sandbox::project_write_available()
            && roots.is_empty()
            && access.offer.is_empty();
    if !contained {
        return Contained::default();
    }
    Contained {
        files: true,
        project_write: true,
        extra_write_roots: roots,
        roots_only: false,
    }
}
