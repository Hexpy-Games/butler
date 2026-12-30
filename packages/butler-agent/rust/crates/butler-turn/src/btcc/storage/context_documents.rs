//! Immutable context documents use the existing BTCC SQLite owner and table.

use crate::btcc::BtccError;
use butler_platform::sqlite::secure_delete;
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::Value;

use super::{BtccRepositories, StorageError, StorageResult};
use crate::btcc::identity::digest;
use crate::btcc::{PortFuture, StorageCode};

/// Every context reference the turn `t` names.
pub(super) const NAMED_REFS: &str = "\
    SELECT value FROM json_each(t.context_json,'$.profileRefs') \
    UNION ALL SELECT value FROM json_each(t.context_json,'$.recentFeedbackRefs') \
    UNION ALL SELECT value FROM json_each(t.context_json,'$.mandatoryHotCacheRefs') \
    UNION ALL SELECT value FROM json_each(t.context_json,'$.optionalHotCacheRefs')";

/// An authority continuation without the prompt, its instructions and the
/// provider's handle to them. The transcript after the prompt stays.
pub(super) const WITHOUT_PROMPT: &str = "json_remove(\
    json_replace(authority_continuation_json,'$.messages[0].content',''),\
    '$.instructions','$.providerContinuation')";

/// A context document to persist, content-addressed by scope and revision.
#[derive(Clone, Debug)]
pub struct ContextDocumentInput {
    pub scope_kind: String,
    pub scope_id: String,
    pub projection_class: String,
    pub source_id: String,
    pub source_revision: String,
    pub content: String,
}

/// A stored context document.
#[derive(Debug, PartialEq)]
pub struct ContextDocumentRead {
    pub context_ref: String,
    pub content_sha256: String,
    pub scope_kind: String,
    pub scope_id: String,
    pub projection_class: String,
    pub source_id: String,
    pub source_revision: String,
    pub content: String,
}

impl BtccRepositories {
    /// Persists a context document and returns its reference.
    pub fn persist_context_document(&self, input: ContextDocumentInput) -> PortFuture<'_, String> {
        Box::pin(async move {
            self.storage
                .execute(move |db| persist(db, &input))
                .await
                .map_err(BtccError::from)
        })
    }

    /// Legacy resolution checks content; the structured read additionally checks
    /// scope, public source identities and the complete context-reference hash.
    pub fn resolve_context_document(&self, reference: String) -> PortFuture<'_, String> {
        Box::pin(async move {
            self.storage
                .execute(move |db| resolve(db, &reference))
                .await
                .map_err(BtccError::from)
        })
    }

    /// Reads a context document by reference.
    pub fn read_context_document(&self, reference: String) -> PortFuture<'_, ContextDocumentRead> {
        Box::pin(async move {
            self.storage
                .execute(move |db| read(db, &reference))
                .await
                .map_err(BtccError::from)
        })
    }

    /// Whether a document the turn names is gone.
    pub(in crate::btcc) fn context_documents_missing(
        &self,
        turn_id: String,
    ) -> PortFuture<'_, bool> {
        Box::pin(async move {
            self.storage
                .execute(move |db| {
                    db.query_row(
                        &format!(
                            "SELECT EXISTS(SELECT 1 FROM btcc_turns t WHERE t.turn_id=?1 \
                             AND EXISTS(SELECT 1 FROM ({NAMED_REFS}) named WHERE NOT EXISTS(\
                             SELECT 1 FROM btcc_context_documents d \
                             WHERE d.context_ref=named.value)))"
                        ),
                        [turn_id],
                        |row| row.get(0),
                    )
                    .map_err(StorageError::sqlite)
                })
                .await
                .map_err(BtccError::from)
        })
    }

    pub(in crate::btcc) fn attend_turn(&self, turn_id: String) -> PortFuture<'_, ()> {
        Box::pin(async move {
            self.storage
                .execute(move |db| {
                    db.execute(
                        "UPDATE btcc_turns SET context_json=json_set(context_json,'$.scheduleRun.unattended',json('false')) \
                         WHERE turn_id=?1 AND semantic_state='admitted' AND json_extract(context_json,'$.scheduleRun.unattended')=1",
                        [turn_id],
                    )
                    .map_err(StorageError::sqlite)?;
                    Ok(())
                })
                .await
                .map_err(BtccError::from)
        })
    }

    /// Points an admitted turn at renewed user and project documents. Its
    /// session documents stay; the prompt of a stored continuation goes.
    pub(in crate::btcc) fn replace_shared_references(
        &self,
        turn_id: String,
        references: Vec<(&'static str, Vec<String>)>,
        rules: Option<Value>,
    ) -> PortFuture<'_, ()> {
        Box::pin(async move {
            self.storage
                .execute(move |db| {
                    secure_delete(db, StorageError::sqlite, |db| {
                        replace_shared(db, &turn_id, references, rules)
                    })
                })
                .await
                .map_err(BtccError::from)
        })
    }
}

fn replace_shared(
    db: &mut Connection,
    turn_id: &str,
    references: Vec<(&'static str, Vec<String>)>,
    rules: Option<Value>,
) -> StorageResult<()> {
    let tx = db.transaction().map_err(StorageError::sqlite)?;
    let stored: Option<String> = tx
        .query_row(
            "SELECT context_json FROM btcc_turns WHERE turn_id=?1 AND semantic_state='admitted'",
            [turn_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(StorageError::sqlite)?;
    let Some(text) = stored else {
        return Ok(());
    };
    let mut context = super::common::json(&text, StorageCode::InvalidTurnContext)?;
    let object = context.as_object_mut().ok_or_else(|| {
        super::common::error(
            StorageCode::InvalidTurnContext,
            "BTCC Turn context must be an object",
        )
    })?;
    for (field, mut refs) in references {
        for current in object
            .get(field)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            let session: bool = tx
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM btcc_context_documents \
                     WHERE context_ref=?1 AND scope_kind='session')",
                    [current],
                    |row| row.get(0),
                )
                .map_err(StorageError::sqlite)?;
            if session {
                refs.push(current.to_owned());
            }
        }
        object.insert(field.to_owned(), refs.into());
    }
    match rules {
        Some(rules) => object.insert("rememberedRuleSnapshot".to_owned(), rules),
        None => object.remove("rememberedRuleSnapshot"),
    };
    tx.execute(
        &format!(
            "UPDATE btcc_turns SET context_json=?2, \
             authority_continuation_json={WITHOUT_PROMPT} WHERE turn_id=?1"
        ),
        params![turn_id, super::common::stringify(&context)?],
    )
    .map_err(StorageError::sqlite)?;
    tx.commit().map_err(StorageError::sqlite)
}

fn persist(db: &Connection, input: &ContextDocumentInput) -> StorageResult<String> {
    let content_sha256 = digest(&input.content);
    let reference = reference(
        &input.scope_kind,
        &input.scope_id,
        &input.projection_class,
        &input.source_id,
        &input.source_revision,
        &content_sha256,
    );
    db.execute(
        "INSERT INTO btcc_context_documents \
         (context_ref, content_sha256, scope_kind, scope_id, projection_class, \
          source_id, source_revision, content, created_at) \
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,strftime('%Y-%m-%dT%H:%M:%fZ','now')) \
         ON CONFLICT DO UPDATE SET created_at=excluded.created_at",
        params![
            reference,
            content_sha256,
            input.scope_kind,
            input.scope_id,
            input.projection_class,
            input.source_id,
            input.source_revision,
            input.content
        ],
    )
    .map_err(StorageError::sqlite)?;
    Ok(reference)
}

fn resolve(db: &Connection, reference: &str) -> StorageResult<String> {
    let row: Option<(String, String)> = db
        .query_row(
            "SELECT content, content_sha256 FROM btcc_context_documents WHERE context_ref = ?1",
            [reference],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .map_err(StorageError::sqlite)?;
    match row {
        Some((content, hash)) if digest(&content) == hash => Ok(content),
        _ => Err(StorageError::new(
            StorageCode::ContextDocumentUnavailable,
            format!("BTCC context document is unavailable or corrupt: {reference}"),
        )),
    }
}

fn read(db: &Connection, key: &str) -> StorageResult<ContextDocumentRead> {
    let row = db
        .query_row(
            "SELECT context_ref, content_sha256, scope_kind, scope_id, projection_class, \
         source_id, source_revision, content FROM btcc_context_documents WHERE context_ref = ?1",
            [key],
            |row| {
                Ok(ContextDocumentRead {
                    context_ref: row.get(0)?,
                    content_sha256: row.get(1)?,
                    scope_kind: row.get(2)?,
                    scope_id: row.get(3)?,
                    projection_class: row.get(4)?,
                    source_id: row.get(5)?,
                    source_revision: row.get(6)?,
                    content: row.get(7)?,
                })
            },
        )
        .optional()
        .map_err(StorageError::sqlite)?;
    let invalid = || {
        StorageError::new(
            StorageCode::BtccContextDocumentIdentityInvalid,
            "btcc_context_document_identity_invalid",
        )
    };
    let row = row.ok_or_else(invalid)?;
    if !is_sha256(key)
        || row.context_ref != key
        || !is_sha256(&row.content_sha256)
        || digest(&row.content) != row.content_sha256
        || !matches!(
            row.projection_class.as_str(),
            "profile" | "recent_feedback" | "mandatory_hot_cache" | "optional_hot_cache"
        )
        || !matches!(row.scope_kind.as_str(), "user" | "session" | "project")
        || !is_public_identity(&row.source_id)
        || !is_public_identity(&row.source_revision)
        || reference(
            &row.scope_kind,
            &row.scope_id,
            &row.projection_class,
            &row.source_id,
            &row.source_revision,
            &row.content_sha256,
        ) != key
    {
        return Err(invalid());
    }
    Ok(row)
}

fn reference(
    scope: &str,
    scope_id: &str,
    class: &str,
    source: &str,
    revision: &str,
    hash: &str,
) -> String {
    digest(
        &[
            "btcc-context-document.v1",
            scope,
            scope_id,
            class,
            source,
            revision,
            hash,
        ]
        .join("\0"),
    )
}
fn is_sha256(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || matches!(byte, b'a'..=b'f'))
}
fn is_public_identity(value: &str) -> bool {
    (1..=160).contains(&value.len())
        && value
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphanumeric)
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"._:@-".contains(&byte))
}
