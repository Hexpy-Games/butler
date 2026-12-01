//! Artifacts (stored kinds doc, document, output): their 종류 and the counts of the 종류 and 세션 filters.
use super::AppStorageError;
use super::item::sql;
use rusqlite::{Connection, params_from_iter, types::Value as Sql};
use serde_json::{Value, json};
use std::collections::HashMap;

/// The 종류 values in menu order.
pub(super) const TYPES: [&str; 5] = ["document", "image", "video", "page", "other"];

pub(super) fn is_kind(kind: &str) -> bool {
    matches!(kind, "doc" | "document" | "output")
}

/// The 종류 of Library row `l`, NULL for kinds that are not artifacts. A specific MIME type decides; a generic one
/// (none, application/octet-stream, text/plain) defers to the name's extension. Editable documents are markdown,
/// published outputs are web pages; files use their stored MIME type and name.
pub(super) const TYPE_SQL: &str = "(SELECT CASE
    WHEN l.kind NOT IN ('doc','document','output') THEN NULL
    WHEN m LIKE 'image/%' THEN 'image'
    WHEN m LIKE 'video/%' THEN 'video'
    WHEN m IN ('text/html','application/xhtml+xml') THEN 'page'
    WHEN m NOT IN ('','application/octet-stream','text/plain') THEN CASE
        WHEN m LIKE 'text/%' OR m IN ('application/pdf','application/json','application/rtf','application/msword')
            OR m LIKE 'application/vnd.openxmlformats-officedocument.%'
            OR m LIKE 'application/vnd.oasis.opendocument.%'
            OR m LIKE 'application/vnd.ms-%' THEN 'document'
        ELSE 'other' END
    WHEN e IN ('png','jpg','jpeg','gif','webp','svg','avif','heic','bmp') THEN 'image'
    WHEN e IN ('mp4','mov','webm','m4v') THEN 'video'
    WHEN e IN ('html','htm') THEN 'page'
    WHEN e IN ('md','markdown','txt','pdf','csv','json','rtf','doc','docx','ppt','pptx','xls','xlsx','hwp','hwpx','odt')
        OR m='text/plain' THEN 'document'
    ELSE 'other' END
    FROM (SELECT
        CASE WHEN instr(x,';')>0 THEN trim(substr(x,1,instr(x,';')-1)) ELSE x END AS m,
        CASE WHEN instr(n,'.')>0 THEN lower(replace(n,rtrim(n,replace(n,'.','')),'')) ELSE '' END AS e
        FROM (SELECT
            lower(CASE l.kind WHEN 'doc' THEN 'text/markdown' WHEN 'output' THEN 'text/html'
                ELSE COALESCE(json_extract(l.payload,'$.file.mime_type'),'') END) AS x,
            COALESCE(json_extract(l.payload,'$.file.safe_name'),l.title) AS n)))";

pub(super) fn types(
    db: &Connection,
    scope: &str,
    args: &[Sql],
) -> Result<Vec<Value>, AppStorageError> {
    let mut statement = db
        .prepare(&format!(
            "SELECT {TYPE_SQL},COUNT(*) FROM browser_library l WHERE {scope} GROUP BY 1"
        ))
        .map_err(sql)?;
    let counts = statement
        .query_map(params_from_iter(args), |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
        })
        .map_err(sql)?
        .collect::<Result<HashMap<_, _>, _>>()
        .map_err(sql)?;
    Ok(TYPES
        .into_iter()
        .filter_map(|kind| {
            counts
                .get(kind)
                .map(|count| json!({"type": kind, "count": count}))
        })
        .collect())
}

pub(super) fn sessions(
    db: &Connection,
    scope: &str,
    args: &[Sql],
) -> Result<Vec<Value>, AppStorageError> {
    let mut statement = db
        .prepare(&format!(
            "SELECT c.id,c.title,COUNT(*) FROM browser_library l JOIN chats c ON c.id=json_extract(l.payload,'$.session') WHERE {scope} GROUP BY c.id ORDER BY 3 DESC,c.title"
        ))
        .map_err(sql)?;
    statement
        .query_map(params_from_iter(args), |r| {
            Ok(json!({"id": r.get::<_, String>(0)?, "title": r.get::<_, String>(1)?, "count": r.get::<_, i64>(2)?}))
        })
        .map_err(sql)?
        .collect::<Result<_, _>>()
        .map_err(sql)
}
