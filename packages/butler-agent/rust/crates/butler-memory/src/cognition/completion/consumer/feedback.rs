//! Retry rule work without blocking queue, catch-up or projection work.
use super::{MemorySyncPoll, process::Input};
use crate::cognition::CognitionResult;
pub(super) async fn drain(input: &Input) -> CognitionResult<Option<MemorySyncPoll>> {
    if input.target.is_some() {
        return Ok(None);
    }
    #[cfg(feature = "e2e-fixtures")]
    if input.instruction_owner.capture_drain_held().await {
        return Ok(None);
    }
    match input.instruction_owner.drain_due().await {
        Ok(count) if count > 0 => Ok(Some(MemorySyncPoll::Processed)),
        Err(error) => {
            if error.message() != "rule_write_busy" {
                eprintln!("[memory] rule work pending: {}", error.root_code());
            }
            Ok(None)
        }
        Ok(_) => Ok(None),
    }
}
