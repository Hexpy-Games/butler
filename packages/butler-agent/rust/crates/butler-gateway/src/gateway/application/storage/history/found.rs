//! Delivered citations and driven visits, read from bounded newest-first lists.
use super::{AppStorageError, start::preview_path};
use butler_runtime::capabilities::answer_links;
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

const SQL: fn(rusqlite::Error) -> AppStorageError = AppStorageError::sqlite;

pub(in crate::gateway::application) fn save(
    db: &Connection,
    message: &str,
    chat: &str,
    text: &str,
    blocks: Option<&Value>,
    created_at: &str,
) -> Result<(), AppStorageError> {
    db.execute(
        "DELETE FROM browser_found_links WHERE message_id=?1",
        [message],
    )
    .map_err(SQL)?;
    let at = chrono::DateTime::parse_from_rfc3339(created_at).map_or(0, |at| at.timestamp_millis());
    let mut insert = db
        .prepare_cached(
            "INSERT INTO browser_found_links(message_id,position,chat_id,url,label,note,created_at)
         VALUES(?1,?2,?3,?4,?5,?6,?7)",
        )
        .map_err(SQL)?;
    for (position, link) in answer_links::extract(text, blocks).into_iter().enumerate() {
        insert
            .execute(params![
                message, position, chat, link.url, link.label, link.note, at
            ])
            .map_err(SQL)?;
    }
    Ok(())
}

pub(super) fn backfill(db: &Connection) -> Result<(), AppStorageError> {
    let mut query = db
        .prepare(
            "SELECT m.id,m.chat_id,m.text,m.blocks_json,coalesce(m.updated_at,m.created_at)
         FROM (SELECT id FROM chats WHERE archived=0 ORDER BY updated_at DESC LIMIT 50) recent
         JOIN messages m ON m.chat_id=recent.id WHERE m.role='assistant' AND m.status='delivered'",
        )
        .map_err(SQL)?;
    let mut rows = query.query([]).map_err(SQL)?;
    while let Some(r) = rows.next().map_err(SQL)? {
        let blocks = r
            .get::<_, Option<String>>(3)
            .map_err(SQL)?
            .and_then(|s| serde_json::from_str(&s).ok());
        save(
            db,
            &r.get::<_, String>(0).map_err(SQL)?,
            &r.get::<_, String>(1).map_err(SQL)?,
            &r.get::<_, String>(2).map_err(SQL)?,
            blocks.as_ref(),
            &r.get::<_, String>(4).map_err(SQL)?,
        )?;
    }
    Ok(())
}

struct Page {
    url: String,
    label: String,
    note: Option<String>,
    chat: String,
    conversation_title: String,
    at: i64,
    kind: &'static str,
}

fn page(r: &Row<'_>, kind: &'static str) -> rusqlite::Result<Page> {
    Ok(Page {
        url: r.get(0)?,
        label: r.get(1)?,
        note: r.get(2)?,
        chat: r.get(3)?,
        conversation_title: r.get(4)?,
        at: r.get(5)?,
        kind,
    })
}

pub(super) fn list(
    db: &Connection,
    limit: usize,
    exclude: Option<&str>,
) -> Result<Value, AppStorageError> {
    let mut cited = db.prepare_cached(
        "SELECT f.url,f.label,f.note,c.id,c.title,f.created_at
         FROM browser_found_links f INDEXED BY browser_found_links_time
         CROSS JOIN chats c ON c.id=f.chat_id
         WHERE c.archived=0 AND c.id IS NOT ?1 ORDER BY f.created_at DESC,f.message_id,f.position LIMIT 200",
    ).map_err(SQL)?;
    let mut pages = cited
        .query_map([exclude], |r| page(r, "cited"))
        .map_err(SQL)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(SQL)?;
    let mut visited = db
        .prepare_cached(
            "SELECT h.url,h.title,NULL,c.id,c.title,h.visited_at
         FROM browser_history h INDEXED BY browser_history_driven_time
         CROSS JOIN chats c ON c.id=h.conversation_id
         WHERE h.butler_driven=1 AND c.archived=0 AND c.id IS NOT ?1
         ORDER BY h.visited_at DESC,h.id DESC LIMIT 200",
        )
        .map_err(SQL)?;
    let cited_urls: HashSet<_> = pages.iter().map(|p| p.url.clone()).collect();
    for row in visited
        .query_map([exclude], |r| page(r, "visited"))
        .map_err(SQL)?
    {
        let row = row.map_err(SQL)?;
        if !cited_urls.contains(&row.url) {
            pages.push(row);
        }
    }
    pages.sort_by_key(|p| std::cmp::Reverse(p.at));
    details(db, pages, limit)
}

fn details(db: &Connection, pages: Vec<Page>, limit: usize) -> Result<Value, AppStorageError> {
    let mut seen = HashSet::new();
    let mut chats = HashMap::new();
    let mut items = Vec::new();
    let mut query = db
        .prepare_cached("SELECT id,title,favicon,preview<>'' FROM browser_history_url WHERE url=?1")
        .map_err(SQL)?;
    for page in pages {
        let count = chats.entry(page.chat.clone()).or_insert(0);
        if *count == 3 || !seen.insert(page.url.clone()) {
            continue;
        }
        *count += 1;
        let (title, favicon, preview) = query
            .query_row([&page.url], |r| {
                Ok((
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    preview_path(r.get(0)?, r.get(3)?),
                ))
            })
            .optional()
            .map_err(SQL)?
            .unwrap_or((page.label, String::new(), None));
        items.push(json!({"url":page.url,"title":title,"favicon":favicon,"preview":preview,
            "note":page.note,"kind":page.kind,"conversation":{"id":page.chat,"title":page.conversation_title},"at":page.at}));
        if items.len() == limit {
            break;
        }
    }
    Ok(json!({"items":items}))
}
