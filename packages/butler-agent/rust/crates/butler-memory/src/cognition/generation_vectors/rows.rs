//! Generation vector rows and the LanceDB store they are written to.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use crate::cognition::CognitionCode;
use arrow_array::{
    Array, ArrayRef, FixedSizeListArray, Float32Array, RecordBatch, RecordBatchIterator,
    StringArray,
};
use arrow_schema::{DataType, Field, Schema, SchemaRef};
use futures_util::TryStreamExt;
use lancedb::{
    Table,
    query::{ExecutableQuery, QueryBase, Select},
};
use serde_json::json;
use sha2::{Digest, Sha256};

use crate::{
    cognition::{
        CognitionError, CognitionPathEnvironment, CognitionResult, MemoryGenerationHandle,
        MemoryGenerationTarget, assert_mutation_authority, ensure_data_authority,
        lance_maintenance, lance_store, vector_optimize::delete_vector_keys,
    },
    coordination::CognitionWriteLease,
};

const TABLE: &str = "butler_memory";
const DIMENSION: usize = 1024;
/// Rows one upsert may carry. A rebuild writes hundreds at a time; a live
/// write is a handful.
pub(crate) const MAX_ROWS: usize = 1024;

#[derive(Clone)]
pub(crate) struct GenerationVectorRow {
    pub vector_key: String,
    pub generation: String,
    pub record_kind: String,
    pub owner_id: String,
    pub owner_revision: String,
    pub source_revision: String,
    pub embedding_chunk_id: String,
    pub embedding_version: String,
    pub project_id: String,
    pub origin_kind: String,
    pub source_kind: String,
    pub conversation_session_id: Option<String>,
    pub source_observed_at: String,
    pub source_refs_json: String,
    pub vector: Vec<f32>,
}

impl GenerationVectorRow {
    pub(crate) fn identity(
        generation: &str,
        kind: &str,
        owner: &str,
        revision: &str,
        text: &str,
        version: &str,
    ) -> (String, String) {
        let chunk = digest(&json!(["embedding-chunk", revision, 0, text]).to_string());
        let key = digest(
            &json!([
                "memory-vector",
                generation,
                kind,
                owner,
                revision,
                chunk,
                version
            ])
            .to_string(),
        );
        (chunk, key)
    }
}

/// SHA-256 of an identity's compact JSON array. The array is encoded with
/// `Value`'s `Display`, which cannot fail, so the hash always covers every
/// part.
fn digest(json: &str) -> String {
    format!("{:x}", Sha256::digest(json.as_bytes()))
}

pub(crate) struct GenerationVectorStore {
    data_root: PathBuf,
    paths: CognitionPathEnvironment,
}

impl GenerationVectorStore {
    pub(crate) fn new(data_root: PathBuf, paths: CognitionPathEnvironment) -> Self {
        Self { data_root, paths }
    }

    /// Caller retains the write lease until the SDK mutation and receipt query
    /// finish. Physical maintenance runs separately after releasing the lease.
    pub(crate) fn upsert<'a>(
        &'a self,
        lease: &CognitionWriteLease,
        target: &'a MemoryGenerationTarget,
        generation: &'a MemoryGenerationHandle,
        rows: &'a [GenerationVectorRow],
    ) -> impl Future<Output = CognitionResult<String>> + Send + 'a {
        let lock = self.paths.consolidation_lock(&self.data_root);
        let lease_check = lease
            .assert_for_path(&lock)
            .map_err(|source| error(CognitionCode::MemoryWriteBusy).with_source(source));
        async move {
            lease_check?;
            if !valid_rows(rows, generation) {
                return Err(error(CognitionCode::MemoryVectorRowsInvalid));
            }
            let root = self.write_root(target, generation)?;
            let schema = schema();
            let table = open_or_create(&root, &schema).await?;
            let schema = check_schema(&table, &schema).await?;
            // One versioned write replaces the rows of any key already stored.
            // Started SDK writes are awaited to completion while the caller holds the lease.
            let mut upsert = table.merge_insert(&["vector_key"]);
            upsert
                .when_matched_update_all(None)
                .when_not_matched_insert_all();
            upsert
                .execute(Box::new(RecordBatchIterator::new(
                    [Ok(batch(rows, schema.clone())?)],
                    schema,
                )))
                .await
                .map_err(unavailable)?;
            let receipt = persisted_receipt_in_table(&table, generation, rows)
                .await?
                .ok_or_else(|| error(CognitionCode::MemoryVectorReceiptMismatch))?;
            Ok(receipt)
        }
    }

    pub(crate) fn delete_retired<'a>(
        &'a self,
        lease: &CognitionWriteLease,
        target: &'a MemoryGenerationTarget,
        generation: &'a MemoryGenerationHandle,
        keys: &'a [String],
    ) -> impl Future<Output = CognitionResult<()>> + Send + 'a {
        let lock = self.paths.consolidation_lock(&self.data_root);
        let lease_check = lease
            .assert_for_path(&lock)
            .map_err(|source| error(CognitionCode::MemoryWriteBusy).with_source(source));
        async move {
            lease_check?;
            let store = Self::new(self.data_root.clone(), self.paths.clone());
            let (target, generation) = (target.clone(), generation.clone());
            let root = tokio::task::spawn_blocking(move || store.write_root(&target, &generation))
                .await
                .map_err(|source| {
                    error(CognitionCode::VectorStoreUnavailable).with_source(source)
                })??;
            let table = lance_store::shared(&root, TABLE)
                .await
                .map_err(unavailable)?;
            delete_vector_keys(&table, keys, || Ok(())).await?;
            Ok(())
        }
    }

    fn write_root(
        &self,
        target: &MemoryGenerationTarget,
        generation: &MemoryGenerationHandle,
    ) -> CognitionResult<PathBuf> {
        assert_mutation_authority(&self.data_root, &self.paths, target, generation)?;
        let root = generation.root.join("butler.lance");
        let table_root = root.join("butler_memory.lance");
        ensure_data_authority(
            &self.data_root,
            &[
                &generation.root,
                &root,
                &table_root,
                &table_root.join("data"),
                &table_root.join("_versions"),
                &table_root.join("_transactions"),
                &table_root.join("_indices"),
                &table_root.join("_deletions"),
            ],
        )?;
        Ok(root)
    }

    /// Physical, best-effort maintenance after durable rows and receipts are
    /// published and the caller has released its write lease. The generation
    /// handle pins the directory; Lance commits immutable replacement fragments
    /// optimistically, so concurrent writes remain authoritative.
    pub(crate) async fn maintain(
        &self,
        target: &MemoryGenerationTarget,
        generation: &MemoryGenerationHandle,
        prune: bool,
    ) -> CognitionResult<()> {
        let store = Self::new(self.data_root.clone(), self.paths.clone());
        let (target, generation) = (target.clone(), generation.clone());
        let root = tokio::task::spawn_blocking(move || -> CognitionResult<Option<PathBuf>> {
            assert_mutation_authority(&store.data_root, &store.paths, &target, &generation)?;
            let root = generation.root.join("butler.lance");
            ensure_data_authority(&store.data_root, &[&generation.root, &root])?;
            Ok(root.exists().then_some(root))
        })
        .await
        .map_err(|source| error(CognitionCode::VectorStoreUnavailable).with_source(source))??;
        let Some(root) = root else {
            return Ok(());
        };
        // Use the serving handle, as vector optimize does. In LanceDB 0.27.2
        // DatasetConsistencyWrapper::update cannot replace a newer cached
        // version with an older one; reads also check the committed manifest.
        let table = match lance_store::shared(&root, TABLE).await {
            Ok(table) => table,
            Err(lancedb::Error::TableNotFound { .. }) => return Ok(()),
            Err(source) => return Err(unavailable(source)),
        };
        if prune {
            lance_maintenance::prune_old_versions(&table)
                .await
                .map_err(unavailable)?;
        }
        let compacted = lance_maintenance::compact_if_fragmented(&table)
            .await
            .map_err(unavailable)?;
        // Compaction supersedes the fragments it rewrote; pruning after it keeps
        // at most the retained versions' references to them.
        if compacted {
            lance_maintenance::prune_old_versions(&table)
                .await
                .map_err(unavailable)?;
        }
        Ok(())
    }
}

/// The completion receipt of one unit: its own stored vector key.
pub(crate) fn unit_receipt(row: &GenerationVectorRow) -> String {
    json!({"generation":row.generation,"embedding_version":row.embedding_version,
    "vector_keys":[row.vector_key],"row_count":1})
    .to_string()
}

/// One to [`MAX_ROWS`] rows of this generation, each with a finite vector of
/// the model dimension and full-length keys.
fn valid_rows(rows: &[GenerationVectorRow], generation: &MemoryGenerationHandle) -> bool {
    (1..=MAX_ROWS).contains(&rows.len())
        && rows.iter().all(|row| {
            row.generation == generation.generation_id
                && row.vector.len() == DIMENSION
                && row.vector.iter().all(|value| value.is_finite())
                && row.vector_key.len() == 64
                && row.embedding_chunk_id.len() == 64
        })
}

pub(crate) async fn persisted_receipt(
    data_root: &Path,
    generation: &MemoryGenerationHandle,
    rows: &[GenerationVectorRow],
) -> CognitionResult<Option<String>> {
    if rows.is_empty() {
        return Ok(None);
    }
    let root = generation.root.join("butler.lance");
    ensure_data_authority(
        data_root,
        &[&generation.root, &root, &root.join("butler_memory.lance")],
    )?;
    if !root.exists() {
        return Ok(None);
    }
    let table = match lance_store::shared(&root, TABLE).await {
        Ok(table) => table,
        Err(lancedb::Error::TableNotFound { .. }) => return Ok(None),
        Err(source) => return Err(unavailable(source)),
    };
    persisted_receipt_in_table(&table, generation, rows).await
}

async fn persisted_receipt_in_table(
    table: &Table,
    generation: &MemoryGenerationHandle,
    rows: &[GenerationVectorRow],
) -> CognitionResult<Option<String>> {
    let predicate = format!(
        "vector_key IN ({})",
        rows.iter()
            .map(|row| format!("'{}'", row.vector_key))
            .collect::<Vec<_>>()
            .join(",")
    );
    let batches = table
        .query()
        .only_if(predicate)
        .select(Select::columns(&COLUMNS[..15]))
        .limit(rows.len() + 1)
        .execute()
        .await
        .map_err(unavailable)?
        .try_collect::<Vec<_>>()
        .await
        .map_err(unavailable)?;
    let mut seen = Vec::new();
    for batch in batches {
        for index in 0..batch.num_rows() {
            let key = text(&batch, 0, index)?;
            let Some(wanted) = rows.iter().find(|row| row.vector_key == key) else {
                return Ok(None);
            };
            let expected = [
                wanted.vector_key.as_str(),
                wanted.generation.as_str(),
                wanted.record_kind.as_str(),
                wanted.owner_id.as_str(),
                wanted.owner_revision.as_str(),
                wanted.source_revision.as_str(),
                wanted.embedding_chunk_id.as_str(),
                wanted.embedding_version.as_str(),
                wanted.project_id.as_str(),
                wanted.origin_kind.as_str(),
                wanted.source_kind.as_str(),
            ];
            if expected
                .iter()
                .enumerate()
                .any(|(column, value)| text(&batch, column, index).ok().as_deref() != Some(*value))
                || optional_text(&batch, 11, index)? != wanted.conversation_session_id
                || text(&batch, 12, index)? != wanted.source_observed_at
                || text(&batch, 13, index)? != wanted.source_refs_json
                || !text(&batch, 14, index)?.is_empty()
            {
                return Ok(None);
            }
            seen.push(key);
        }
    }
    if seen.len() != rows.len() || rows.iter().any(|row| !seen.contains(&row.vector_key)) {
        return Ok(None);
    }
    seen.sort();
    let Some(version) = rows.first().map(|row| &row.embedding_version) else {
        return Ok(None);
    };
    if rows.iter().any(|row| row.embedding_version != *version) {
        return Ok(None);
    }
    Ok(Some(
        json!({"generation":generation.generation_id,"embedding_version":version,
        "vector_keys":seen,"row_count":rows.len()})
        .to_string(),
    ))
}

pub(super) const COLUMNS: [&str; 16] = [
    "vector_key",
    "generation",
    "record_kind",
    "owner_id",
    "owner_revision",
    "source_revision",
    "embedding_chunk_id",
    "embedding_version",
    "project_id",
    "origin_kind",
    "source_kind",
    "conversation_session_id",
    "source_observed_at",
    "source_refs_json",
    "text",
    "vector",
];

fn schema() -> SchemaRef {
    let mut fields = COLUMNS[..15]
        .iter()
        .map(|name| Field::new(*name, DataType::Utf8, *name == "conversation_session_id"))
        .collect::<Vec<_>>();
    fields.push(Field::new(
        "vector",
        DataType::FixedSizeList(
            Arc::new(Field::new("item", DataType::Float32, true)),
            i32::try_from(DIMENSION).unwrap_or(i32::MAX),
        ),
        false,
    ));
    Arc::new(Schema::new(fields))
}

/// The generation's table, created empty on first use.
async fn open_or_create(root: &Path, schema: &SchemaRef) -> CognitionResult<Table> {
    match lance_store::shared(root, TABLE).await {
        Ok(table) => Ok(table),
        Err(lancedb::Error::TableNotFound { .. }) => {
            lance_store::connect(root)
                .await
                .map_err(unavailable)?
                .create_empty_table(TABLE, schema.clone())
                .execute()
                .await
                .map_err(unavailable)?;
            lance_store::shared(root, TABLE).await.map_err(unavailable)
        }
        Err(source) => Err(unavailable(source)),
    }
}

fn unavailable(source: lancedb::Error) -> CognitionError {
    if std::env::var("BUTLER_MEMORY_SYNC_TRACE").as_deref() == Ok("1") {
        butler_core::diagnostic!("[memory-vector-store-trace] {source:?}");
    }
    error(CognitionCode::MemoryVectorStoreUnavailable).with_source(source)
}

async fn check_schema(table: &Table, expected: &SchemaRef) -> CognitionResult<SchemaRef> {
    let actual = table.schema().await.map_err(unavailable)?;
    if actual.fields().len() != expected.fields().len()
        || actual
            .fields()
            .iter()
            .zip(expected.fields())
            .any(|(a, b)| a.name() != b.name() || !a.data_type().equals_datatype(b.data_type()))
    {
        return Err(error(CognitionCode::MemoryVectorSchemaMismatch));
    }
    // JS Arrow fields are nullable and its vector child has a different name.
    // These do not change the stored values; retain the existing table schema.
    Ok(actual)
}

fn batch(rows: &[GenerationVectorRow], schema: SchemaRef) -> CognitionResult<RecordBatch> {
    let strings = |f: fn(&GenerationVectorRow) -> &str| -> ArrayRef {
        Arc::new(StringArray::from_iter_values(rows.iter().map(f)))
    };
    let DataType::FixedSizeList(child, dimension) = schema.field(15).data_type() else {
        return Err(error(CognitionCode::MemoryVectorSchemaMismatch));
    };
    let arrays: Vec<ArrayRef> = vec![
        strings(|r| &r.vector_key),
        strings(|r| &r.generation),
        strings(|r| &r.record_kind),
        strings(|r| &r.owner_id),
        strings(|r| &r.owner_revision),
        strings(|r| &r.source_revision),
        strings(|r| &r.embedding_chunk_id),
        strings(|r| &r.embedding_version),
        strings(|r| &r.project_id),
        strings(|r| &r.origin_kind),
        strings(|r| &r.source_kind),
        Arc::new(StringArray::from(
            rows.iter()
                .map(|r| r.conversation_session_id.as_deref())
                .collect::<Vec<_>>(),
        )),
        strings(|r| &r.source_observed_at),
        strings(|r| &r.source_refs_json),
        Arc::new(StringArray::from_iter_values(rows.iter().map(|_| ""))),
        Arc::new(FixedSizeListArray::new(
            child.clone(),
            *dimension,
            Arc::new(Float32Array::from(
                rows.iter()
                    .flat_map(|row| row.vector.iter().copied())
                    .collect::<Vec<_>>(),
            )),
            None,
        )),
    ];
    RecordBatch::try_new(schema, arrays)
        .map_err(|source| error(CognitionCode::MemoryVectorRowsInvalid).with_source(source))
}

pub(super) fn text(batch: &RecordBatch, column: usize, row: usize) -> CognitionResult<String> {
    optional_text(batch, column, row)?.ok_or_else(|| error(CognitionCode::MemoryVectorRowsInvalid))
}
pub(super) fn optional_text(
    batch: &RecordBatch,
    column: usize,
    row: usize,
) -> CognitionResult<Option<String>> {
    let strings = batch
        .column(column)
        .as_any()
        .downcast_ref::<StringArray>()
        .ok_or_else(|| error(CognitionCode::MemoryVectorRowsInvalid))?;
    Ok((!strings.is_null(row)).then(|| strings.value(row).to_owned()))
}
pub(super) fn error(code: CognitionCode) -> CognitionError {
    CognitionError::new(code, code.as_str())
}
