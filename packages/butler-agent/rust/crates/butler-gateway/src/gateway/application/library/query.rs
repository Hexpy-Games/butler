//! Filtered, sorted keyset pages over indexed Library columns.
use super::AppStorageError;
use super::artifact::{TYPE_SQL, is_kind};
use super::item::{self, sql};
use butler_core::search_text::analyze_search_query;
use rusqlite::types::Value as Sql;
use rusqlite::{Connection, OptionalExtension};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::LazyLock;

/// Page size of every Library listing.
const PAGE: usize = 60;
static TYPE_IS: LazyLock<String> = LazyLock::new(|| format!("{TYPE_SQL}=?"));

/// One Library listing: every filter narrows the result (AND).
#[derive(Clone, Debug, Default)]
pub struct AppLibraryQuery {
    /// Comma-separated kinds; `None` lists every kind (agent search).
    pub kind: Option<String>,
    pub search: String,
    pub cursor: String,
    /// A group id, `"none"` for ungrouped items, or with `group_by_name` a group name.
    pub group: Option<String>,
    pub group_by_name: bool,
    /// Items must carry every tag.
    pub tags: Vec<String>,
    pub site: Option<String>,
    /// One of `artifact::TYPES`.
    pub artifact_type: Option<String>,
    /// The chat id in the item's `session`.
    pub session: Option<String>,
    /// The project of the item's chat.
    pub project: Option<String>,
    /// Exactly this item.
    pub id: Option<String>,
    /// RFC 3339 bounds of the captured time, both inclusive.
    pub since: Option<String>,
    pub until: Option<String>,
    /// `new` (default), `old`, `name` or `site`.
    pub sort: String,
    /// Items per page, at most 60.
    pub limit: usize,
}

/// A page: `{items, next_cursor}`; the cursor is opaque to clients.
pub(super) fn page(db: &Connection, query: &AppLibraryQuery) -> Result<Value, AppStorageError> {
    let rows = rows(db, query)?;
    let (items, next) = rows;
    Ok(json!({"items": items, "next_cursor": next}))
}

/// Matching payloads of one page and the cursor of the next page.
pub(super) fn rows(
    db: &Connection,
    query: &AppLibraryQuery,
) -> Result<(Vec<Value>, Option<String>), AppStorageError> {
    let terms = analyze_search_query(&query.search);
    if !query.search.trim().is_empty() && terms.is_empty() {
        return Ok((Vec::new(), None));
    }
    let limit = query.limit.clamp(1, PAGE);
    let (sql_text, args) = statement(query, &terms, limit);
    let mut statement = db.prepare(&sql_text).map_err(sql)?;
    let mut rows = statement
        .query_map(rusqlite::params_from_iter(args), |r| {
            Ok((
                r.get::<_, String>(0)?,
                [
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                ],
                r.get::<_, Option<String>>(5)?,
            ))
        })
        .map_err(sql)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(sql)?;
    let more = rows.len() > limit;
    rows.truncate(limit);
    let next = more
        .then(|| rows.last().map(|(_, keys, _)| cursor(&query.sort, keys)))
        .flatten();
    let mut items = rows
        .iter()
        .map(|(payload, _, artifact_type)| {
            let mut item = item::parse(payload)?;
            if let Some(artifact_type) = artifact_type {
                item["type"] = json!(artifact_type);
            }
            if let Some(key) = super::records::artifact_preview_key(&item) {
                item["previewKey"] = json!(key);
            }
            Ok(item)
        })
        .collect::<Result<Vec<_>, AppStorageError>>()?;
    if query.project.is_some() {
        session_titles(db, &mut items)?;
    }
    Ok((items, next))
}

/// One artifact of a project, as its listing shows it.
pub(in crate::gateway::application) fn project_artifact(
    db: &Connection,
    project: &str,
    id: &str,
) -> Result<Option<Value>, AppStorageError> {
    let query = AppLibraryQuery {
        kind: Some("doc,document,output".to_owned()),
        project: Some(project.to_owned()),
        id: Some(id.to_owned()),
        limit: 1,
        ..AppLibraryQuery::default()
    };
    Ok(rows(db, &query)?.0.into_iter().next())
}

/// The opaque cursor after a row with keys `[created_at, id, title_key, site]`.
fn cursor(sort: &str, [time, id, title, site]: &[String; 4]) -> String {
    match sort {
        "name" => json!([title, id]),
        "site" => json!([site, time, id]),
        _ => json!([time, id]),
    }
    .to_string()
}

/// The SQL of one page and its arguments.
fn statement(query: &AppLibraryQuery, terms: &str, limit: usize) -> (String, Vec<Sql>) {
    let from = if terms.is_empty() {
        "browser_library l"
    } else {
        "browser_library_fts JOIN browser_library l ON l.rowid=browser_library_fts.rowid"
    };
    let type_column = if query
        .kind
        .as_deref()
        .is_some_and(|kinds| kinds.split(',').any(is_kind))
    {
        TYPE_SQL
    } else {
        "NULL"
    };
    let mut sql_text = format!(
        "SELECT CASE WHEN d.id IS NULL THEN l.payload ELSE json_set(l.payload,'$.author',r.author,'$.updatedAt',d.updated_at) END,l.created_at,l.id,l.title_key,l.site,{type_column} FROM {from}"
    );
    sql_text.push_str(" LEFT JOIN documents d ON d.id=l.id LEFT JOIN document_revisions r ON r.document_id=d.id AND r.rev=d.head_rev");
    let (mut clauses, mut args) = filters(query, terms);
    let after = serde_json::from_str::<Vec<String>>(&query.cursor).unwrap_or_default();
    let order = match (query.sort.as_str(), after.as_slice()) {
        ("old", keys) => {
            if let [time, id] = keys {
                push_clause(
                    &mut clauses,
                    &mut args,
                    "(l.created_at,l.id)>(?,?)",
                    vec![time.clone(), id.clone()],
                );
            }
            "l.created_at,l.id"
        }
        ("name", keys) => {
            if let [title, id] = keys {
                push_clause(
                    &mut clauses,
                    &mut args,
                    "(l.title_key,l.id)>(?,?)",
                    vec![title.clone(), id.clone()],
                );
            }
            "l.title_key,l.id"
        }
        ("site", keys) => {
            if let [site, time, id] = keys {
                push_clause(
                    &mut clauses,
                    &mut args,
                    "(l.site>? OR (l.site=? AND (l.created_at,l.id)<(?,?)))",
                    vec![site.clone(), site.clone(), time.clone(), id.clone()],
                );
            }
            "l.site,l.created_at DESC,l.id DESC"
        }
        (_, keys) => {
            if let [time, id] = keys {
                push_clause(
                    &mut clauses,
                    &mut args,
                    "(l.created_at,l.id)<(?,?)",
                    vec![time.clone(), id.clone()],
                );
            }
            "l.created_at DESC,l.id DESC"
        }
    };
    if !clauses.is_empty() {
        sql_text.push_str(" WHERE ");
        sql_text.push_str(&clauses.join(" AND "));
    }
    sql_text.push_str(&format!(" ORDER BY {order} LIMIT {}", limit + 1));
    (sql_text, args)
}

/// Filter clauses and arguments shared by every Library page.
pub(super) fn filters(query: &AppLibraryQuery, terms: &str) -> (Vec<&'static str>, Vec<Sql>) {
    let mut clauses = Vec::new();
    let mut args = Vec::new();
    if !terms.is_empty() {
        push_clause(
            &mut clauses,
            &mut args,
            "browser_library_fts MATCH ?",
            vec![terms.to_owned()],
        );
    }
    if let Some(kind) = &query.kind {
        push_clause(
            &mut clauses,
            &mut args,
            "l.kind IN (SELECT value FROM json_each(?))",
            vec![json!(kind.split(',').collect::<Vec<_>>()).to_string()],
        );
    }
    match query.group.as_deref() {
        None => {}
        Some("none") if !query.group_by_name => {
            push_clause(&mut clauses, &mut args, "l.group_id IS NULL", vec![]);
        }
        Some(name) if query.group_by_name => push_clause(
            &mut clauses,
            &mut args,
            "l.group_id IN (SELECT id FROM browser_library_group WHERE name_key=?)",
            vec![item::key(name)],
        ),
        Some(id) => push_clause(&mut clauses, &mut args, "l.group_id=?", vec![id.to_owned()]),
    }
    for tag in &query.tags {
        push_clause(
            &mut clauses,
            &mut args,
            "l.id IN (SELECT item_id FROM browser_library_item_tag WHERE norm=?)",
            vec![item::key(tag)],
        );
    }
    for (value, clause) in [
        (&query.site, "l.site=?"),
        (&query.session, "json_extract(l.payload,'$.session')=?"),
        (&query.project, "l.project_id=?"),
        (&query.id, "l.id=?"),
    ] {
        if let Some(value) = value {
            push_clause(&mut clauses, &mut args, clause, vec![value.clone()]);
        }
    }
    if let Some(since) = &query.since {
        push_clause(
            &mut clauses,
            &mut args,
            "l.created_at>=?",
            vec![since.clone()],
        );
    }
    if let Some(until) = &query.until {
        push_clause(
            &mut clauses,
            &mut args,
            "l.created_at<=?",
            vec![until.clone()],
        );
    }
    if let Some(artifact_type) = &query.artifact_type {
        push_clause(
            &mut clauses,
            &mut args,
            TYPE_IS.as_str(),
            vec![artifact_type.clone()],
        );
    }
    (clauses, args)
}

fn push_clause(
    clauses: &mut Vec<&'static str>,
    args: &mut Vec<Sql>,
    clause: &'static str,
    values: Vec<String>,
) {
    clauses.push(clause);
    args.extend(values.into_iter().map(Sql::Text));
}

/// Agent search: compact items (id, kind, title, group name, tags, site,
/// capturedAt, url) across kinds unless one is named.
pub(super) fn search(db: &Connection, query: &AppLibraryQuery) -> Result<Value, AppStorageError> {
    let (items, next) = rows(db, query)?;
    let names = group_names(db, &items)?;
    Ok(json!({
        "items": items.iter().map(|item| compact(item, &names)).collect::<Vec<_>>(),
        "more": next.is_some(),
    }))
}

/// The title of each item's chat.
fn session_titles(db: &Connection, items: &mut [Value]) -> Result<(), AppStorageError> {
    let mut statement = db
        .prepare_cached("SELECT title FROM chats WHERE id=?1")
        .map_err(sql)?;
    for item in items {
        let Some(id) = item["session"].as_str() else {
            continue;
        };
        let title = statement
            .query_row([id], |r| r.get::<_, String>(0))
            .optional()
            .map_err(sql)?;
        if let Some(title) = title {
            item["sessionTitle"] = json!(title);
        }
    }
    Ok(())
}

/// Names of the groups the items are in.
pub(super) fn group_names(
    db: &Connection,
    items: &[Value],
) -> Result<HashMap<String, String>, AppStorageError> {
    let mut names = HashMap::new();
    let mut statement = db
        .prepare_cached("SELECT name FROM browser_library_group WHERE id=?1")
        .map_err(sql)?;
    for id in items.iter().filter_map(|item| item["group"].as_str()) {
        if !names.contains_key(id) {
            let name: String = statement.query_row([id], |r| r.get(0)).map_err(sql)?;
            names.insert(id.to_owned(), name);
        }
    }
    Ok(names)
}

/// The fields the agent needs to name and organize an item.
pub(super) fn compact(item: &Value, groups: &HashMap<String, String>) -> Value {
    let mut out = json!({
        "id": item["id"], "kind": item["kind"], "title": item["title"],
        "group": item["group"].as_str().and_then(|id| groups.get(id)),
        "tags": item["tags"], "capturedAt": item["capturedAt"], "url": item["url"],
    });
    if let Some(site) = item["site"].as_str().filter(|site| !site.is_empty()) {
        out["site"] = json!(site);
    }
    if item["asset"].is_string() {
        out["asset"] = item["asset"].clone();
        out["img"] = item["asset"].clone();
    }
    if item["autoTitle"].is_string() {
        out["autoTitle"] = item["autoTitle"].clone();
    }
    out
}
