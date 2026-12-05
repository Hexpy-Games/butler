//! Bounded URL-summary reads for browser start pages.
use super::AppStorageError;
use rusqlite::{Connection, OptionalExtension};
use serde_json::{Value, json};
use std::collections::BTreeMap;

const SQL: fn(rusqlite::Error) -> AppStorageError = AppStorageError::sqlite;

struct Frequent {
    url: String,
    title: String,
    favicon: String,
    visits: i64,
    last_visit: i64,
}

pub(super) fn frequent(db: &Connection, limit: usize) -> Result<Value, AppStorageError> {
    let mut query = db
        .prepare_cached(
            "SELECT url,title,favicon,own_visits,own_last_visit FROM browser_history_url
         WHERE own_visits>1 ORDER BY own_visits DESC,own_last_visit DESC LIMIT 200",
        )
        .map_err(SQL)?;
    let rows = query
        .query_map([], |r| {
            Ok(Frequent {
                url: r.get(0)?,
                title: r.get(1)?,
                favicon: r.get(2)?,
                visits: r.get(3)?,
                last_visit: r.get(4)?,
            })
        })
        .map_err(SQL)?;
    let mut hosts: BTreeMap<String, Frequent> = BTreeMap::new();
    for row in rows {
        let row = row.map_err(SQL)?;
        let Ok(url) = url::Url::parse(&row.url) else {
            continue;
        };
        let Some(host) = url.host_str() else { continue };
        hosts
            .entry(host.strip_prefix("www.").unwrap_or(host).to_owned())
            .and_modify(|site| {
                site.visits += row.visits;
                site.last_visit = site.last_visit.max(row.last_visit);
            })
            .or_insert(row);
    }
    let mut bookmark = db.prepare_cached(
        "SELECT EXISTS(SELECT 1 FROM browser_library WHERE kind='bookmark' AND site IN (?1,?2))",
    ).map_err(SQL)?;
    let mut ranked = hosts.into_iter().collect::<Vec<_>>();
    ranked.sort_by_key(|(_, item)| std::cmp::Reverse((item.visits, item.last_visit)));
    let mut items = Vec::new();
    for (host, row) in ranked {
        if bookmark
            .query_row([&host, &format!("www.{host}")], |r| r.get(0))
            .map_err(SQL)?
        {
            continue;
        }
        items.push(
            json!({"host":host,"url":row.url,"title":row.title,"favicon":row.favicon,
            "visits":row.visits,"lastVisit":row.last_visit}),
        );
        if items.len() == limit {
            break;
        }
    }
    Ok(json!({"items":items}))
}

pub(super) fn recent(db: &Connection, limit: usize) -> Result<Value, AppStorageError> {
    let mut query = db
        .prepare_cached(
            "SELECT id,url,title,favicon,preview<>'',own_last_visit FROM browser_history_url
         WHERE own_last_visit IS NOT NULL ORDER BY own_last_visit DESC LIMIT ?1",
        )
        .map_err(SQL)?;
    let items = query.query_map([limit], |r| {
        let id = r.get::<_,i64>(0)?;
        Ok(json!({"id":id,"url":r.get::<_,String>(1)?,"title":r.get::<_,String>(2)?,
            "favicon":r.get::<_,String>(3)?,"preview":preview_path(id,r.get(4)?),"lastVisit":r.get::<_,i64>(5)?}))
    }).map_err(SQL)?.collect::<Result<Vec<_>,_>>().map_err(SQL)?;
    Ok(json!({"items":items}))
}

pub(super) fn preview(db: &Connection, id: i64) -> Result<Value, AppStorageError> {
    db.query_row(
        "SELECT preview FROM browser_history_url WHERE id=?1 AND preview<>''",
        [id],
        |r| r.get::<_, String>(0),
    )
    .optional()
    .map(Value::from)
    .map_err(SQL)
}

pub(super) fn preview_path(id: i64, has_preview: bool) -> Option<String> {
    has_preview.then(|| format!("/browser-history/previews/{id}"))
}
