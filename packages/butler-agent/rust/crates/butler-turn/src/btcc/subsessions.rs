//! Shared BTCC subsession authority normalization.

mod scope;
mod service;

#[cfg(test)]
pub(crate) use service::tests::delegation_identities_are_byte_stable;

pub(super) use scope::{SubsessionExecutionMode, SubsessionMetadata, read_subsession_metadata};
pub use service::{
    ChildLiveWork, ChildRepair, InterruptedSubsessionEvent, OpenSubtask, StewardDelegationRequest,
    SubsessionCancelRequest, SubsessionChildQueue, SubsessionDirectionRequest, SubsessionEnqueue,
    SubsessionResumeRequest, SubsessionService, SubtaskState, WorkerDelegationRequest,
    WorkerProfile, WorkerProfileReader,
};
