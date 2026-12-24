use butler_platform::sqlite;
use rusqlite::{Connection, OpenFlags};
use std::{
    collections::{HashMap, HashSet},
    path::Path,
};

#[derive(Clone)]
pub(super) struct Label {
    /// The App chat, when the matching rows name one.
    pub(super) chat_id: Option<String>,
    pub(super) title: Option<String>,
    pub(super) kind: String,
    pub(super) archived: bool,
    pub(super) running: bool,
}

/// What the App catalog says about the listed conversations.
pub(super) struct Catalog {
    pub(super) labels: HashMap<String, Label>,
    pub(super) diagnostics: Vec<String>,
    /// Ids a readable catalog has no row for: the App has no such chat. A
    /// conflicting row is not a deletion, so it is not listed here.
    pub(super) deleted: HashSet<String>,
}

/// `ids` pairs each conversation id with its external id, when it has one.
pub(super) fn read(data_root: &Path, ids: &[(String, Option<String>)]) -> Catalog {
    let mut catalog = Catalog {
        labels: HashMap::new(),
        diagnostics: Vec::new(),
        deleted: HashSet::new(),
    };
    if ids.is_empty() {
        return catalog;
    }
    let path = [
        data_root.join("app-server/butler-client.sqlite"),
        data_root.join("app.sqlite"),
    ]
    .into_iter()
    .find(|path| path.exists());
    let Some(path) = path else {
        return catalog;
    };
    if read_labels(&path, ids, &mut catalog).is_err() {
        catalog.deleted.clear();
        catalog.diagnostics.push("catalog_unavailable".into());
    }
    catalog
}

/// Labels `ids` from the database, if it is a catalog that names conversations.
fn read_labels(
    path: &Path,
    ids: &[(String, Option<String>)],
    catalog: &mut Catalog,
) -> rusqlite::Result<()> {
    let db = sqlite::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    db.busy_timeout(std::time::Duration::from_secs(5))?;
    let columns = db
        .prepare("PRAGMA table_info(chats)")?
        .query_map([], |row| row.get::<_, String>(1))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    if !columns
        .iter()
        .any(|column| column == "conversation_session_id")
    {
        return Ok(());
    }
    let branches: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='app_session_branches')",
        [],
        |row| row.get(0),
    )?;
    for (id, external) in ids {
        let rows = matching_labels(&db, branches, id, external.as_deref())?;
        if rows.is_empty() {
            catalog.deleted.insert(id.clone());
        }
        let chats = rows.iter().map(|row| row.0.clone()).collect::<HashSet<_>>();
        let chat_id = chats.iter().next().filter(|_| chats.len() == 1).cloned();
        let distinct = rows
            .into_iter()
            .map(|(_, facts)| facts)
            .collect::<HashSet<_>>();
        if distinct.len() > 1 {
            if catalog.diagnostics.is_empty() {
                catalog.diagnostics.push("catalog_conflict".into());
            }
            continue;
        }
        if let Some((title, kind, archived, running)) = distinct.into_iter().next() {
            catalog.labels.insert(
                id.clone(),
                Label {
                    chat_id,
                    title,
                    kind: kind
                        .filter(|kind| kind == "chat" || kind == "project")
                        .unwrap_or_else(|| "unknown".into()),
                    archived,
                    running,
                },
            );
        }
    }
    Ok(())
}

/// Title, kind, archived and running.
type ChatFacts = (Option<String>, Option<String>, bool, bool);
/// A matching chat: its id and its facts.
type ChatRow = (String, ChatFacts);

// The same ownership rule as butler-gateway sessions/identity.rs resolve_owner.
fn matching_labels(
    db: &Connection,
    branches: bool,
    id: &str,
    external: Option<&str>,
) -> rusqlite::Result<Vec<ChatRow>> {
    let rows = chats_where(db, branches, "conversation_session_id=?1", id)?;
    let Some(external) = external.filter(|_| rows.is_empty()) else {
        return Ok(rows);
    };
    let rows = chats_where(db, branches, "runtime_session_hint=?1", external)?;
    if !rows.is_empty() {
        return Ok(rows);
    }
    let fallback = external.strip_prefix("butler/app-").unwrap_or(external);
    chats_where(
        db,
        branches,
        "id=?1 AND runtime_session_hint IS NULL",
        fallback,
    )
}

fn chats_where(
    db: &Connection,
    branches: bool,
    condition: &str,
    value: &str,
) -> rusqlite::Result<Vec<ChatRow>> {
    let prepared = if branches {
        " AND NOT EXISTS(SELECT 1 FROM app_session_branches b \
          WHERE b.target_session_id=chats.id AND b.state='prepared')"
    } else {
        ""
    };
    db.prepare_cached(&format!(
        "SELECT id,title,kind,archived,EXISTS(SELECT 1 FROM turns t WHERE t.chat_id=chats.id \
         AND t.state IN ('accepted','thinking','streaming','waiting_for_form',\
         'waiting_for_tool','cancelling','retrying')) FROM chats WHERE {condition}{prepared}"
    ))?
    .query_map([value], |row| {
        Ok((
            row.get(0)?,
            (row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?),
        ))
    })?
    .collect()
}
