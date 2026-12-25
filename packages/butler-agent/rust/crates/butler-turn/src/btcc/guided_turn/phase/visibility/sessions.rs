//! Managing conversations is for turns that write the user's own records.
use std::collections::HashSet;

use butler_core::tool_protocol::ToolName;

use super::super::policy::GuidedExecutionPolicy;
use crate::btcc::AccessMode;

pub(super) fn authorize(names: &mut HashSet<String>, policy: &GuidedExecutionPolicy) {
    let name = ToolName::ManageConversationSessions.as_str();
    if policy.canon_writer() && policy.access_mode != AccessMode::ReadOnly {
        names.insert(name.into());
    } else {
        names.remove(name);
    }
}
