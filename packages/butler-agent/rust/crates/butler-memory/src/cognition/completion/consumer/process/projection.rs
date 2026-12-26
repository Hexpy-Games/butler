//! One semantic/cache/vector quantum, shared by serving and rebuild consumers.
use super::Input;
use crate::cognition::CognitionResult;

/// Whether anything was done, and whether a pending window waits for a deletion.
pub(super) async fn process(input: &Input) -> CognitionResult<(bool, bool)> {
    let (projected, generation) = super::project_next(input).await?;
    let cached = super::cache::process(input, generation.as_ref()).await?;
    let vectorized = super::super::vector_schedule::process(input, generation.as_ref()).await?;
    let done = projected == Some(true) || cached.processed || vectorized;
    Ok((done, projected.is_none()))
}
