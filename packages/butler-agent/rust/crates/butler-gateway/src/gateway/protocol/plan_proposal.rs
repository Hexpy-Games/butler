use serde::{Deserialize, Serialize};

/// A reply that proposes what to do; its text is the message's own.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct PlanProposal {
    pub title: String,
    pub status: PlanProposalStatus,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PlanProposalStatus {
    Pending,
    Accepted,
}
