//! Butler-authored conversation messages. Origins are open for S4/S5 kinds.
mod attention;
pub(super) mod briefing;
pub(super) use attention::enqueue_attention;
pub use briefing::{AppBriefingPort, BriefingSpecialDay};
mod command_delivery;
pub(super) use command_delivery::schedule_now;
pub(in crate::gateway::application) mod command_event;
mod decisions;
pub(in crate::gateway::application) mod deletion;
mod failures;
mod gate;
mod notes;
pub(super) use notes::{read as suggestion_notes, since as notes_since};
mod outbox;
pub(in crate::gateway::application) use outbox::{
    enqueue as enqueue_canon, update_payload_with_text as update_canon_payload,
};
mod pause;
pub(super) mod posting;
mod projection;
mod proposal_panel;
mod proposal_routes;
mod proposals;
mod research;
mod retry;
mod work;
pub(super) use failures::{save_reply_quiet, save_wake_quiet};

pub(super) use decisions::Decisions;
pub(super) use gate::{Composing, Gate, Hold};
pub(super) use projection::{origin, quiet, set_origin};

pub(super) use proposals::public_proposals;
