//! The vector side of a purge: deletes the recorded keys and then their bytes
//! from the table files.
use std::path::Path;
use tokio_util::sync::CancellationToken;

use super::{Generation, blocking, error, failed, graph};
use crate::cognition::{
    CognitionCode, CognitionResult, lance_maintenance, lance_store, vector_optimize,
};

const TABLE: &str = "butler_memory";

pub(super) async fn remove(
    generation: &Generation,
    pending: &[String],
    cancellation: &CancellationToken,
) -> CognitionResult<()> {
    if pending.is_empty() {
        return Ok(());
    }
    // A later job may have registered a key again; that vector stays.
    let path = generation.graph.clone();
    let named = blocking(move || graph::named_vector_keys(&path)).await?;
    let keys: Vec<String> = pending
        .iter()
        .filter(|key| !named.contains(*key))
        .cloned()
        .collect();
    let root = generation.root.join("butler.lance");
    if keys.is_empty() || !exists(&root)? {
        return Ok(());
    }
    let table = match lance_store::shared(&root, TABLE).await {
        Ok(table) => table,
        Err(lancedb::Error::TableNotFound { .. }) => return Ok(()),
        Err(source) => return Err(failed(source)),
    };
    vector_optimize::delete_vector_keys(&table, &keys, || {
        if cancellation.is_cancelled() {
            return Err(error(CognitionCode::MemoryOperationAborted));
        }
        Ok(())
    })
    .await?;
    // Also when nothing matched: an earlier attempt may have stopped after deleting.
    lance_maintenance::erase_deleted(&table)
        .await
        .map_err(failed)?;
    lance_store::forget(&root, TABLE);
    Ok(())
}

fn exists(path: &Path) -> CognitionResult<bool> {
    path.try_exists().map_err(failed)
}
