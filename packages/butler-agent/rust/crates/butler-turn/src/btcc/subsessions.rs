//! Shared BTCC subsession authority normalization.

mod scope;
mod service;

pub(super) use scope::{SubsessionExecutionMode, SubsessionMetadata, read_subsession_metadata};
pub use service::{
    ChildLiveWork, ChildRepair, InheritedReading, InterruptedSubsessionEvent, OpenSubtask,
    StewardDelegationRequest, SubsessionCancelRequest, SubsessionChildQueue,
    SubsessionDirectionRequest, SubsessionEnqueue, SubsessionResumeRequest, SubsessionService,
    SubtaskState, WorkerDelegationRequest, WorkerProfile, WorkerProfileReader,
};
