//! Indexed visits; URL summaries make suggestions independent of visit count.
use super::AppStorageError;
use rusqlite::Connection;
pub(in crate::gateway::application) fn create(db: &Connection) -> Result<(), AppStorageError> {
    db.execute_batch("CREATE TABLE IF NOT EXISTS browser_history(
        id INTEGER PRIMARY KEY, url TEXT NOT NULL, title TEXT NOT NULL, favicon TEXT NOT NULL,
        visited_at INTEGER NOT NULL, transition TEXT NOT NULL, tab_kind TEXT NOT NULL,
        conversation_id TEXT, butler_driven INTEGER NOT NULL, source TEXT NOT NULL,
        UNIQUE(url,visited_at));
        CREATE INDEX IF NOT EXISTS browser_history_source ON browser_history(source);
        CREATE INDEX IF NOT EXISTS browser_history_conversation
            ON browser_history(conversation_id) WHERE conversation_id IS NOT NULL;
        CREATE INDEX IF NOT EXISTS browser_history_time ON browser_history(visited_at DESC,id DESC);
        CREATE INDEX IF NOT EXISTS browser_history_driven_time ON browser_history(butler_driven,visited_at DESC,id DESC);
        CREATE INDEX IF NOT EXISTS browser_history_url_time ON browser_history(url,visited_at DESC,id DESC);
        CREATE TABLE IF NOT EXISTS browser_history_url(id INTEGER PRIMARY KEY,url TEXT NOT NULL UNIQUE,
            title TEXT NOT NULL,favicon TEXT NOT NULL,last_visit INTEGER NOT NULL,visits INTEGER NOT NULL);
        CREATE INDEX IF NOT EXISTS browser_history_url_latest ON browser_history_url(last_visit DESC);
        CREATE VIRTUAL TABLE IF NOT EXISTS browser_history_visit_fts USING fts5(terms,prefix='2 3 4');
        CREATE TRIGGER IF NOT EXISTS browser_history_delete AFTER DELETE ON browser_history BEGIN
            DELETE FROM browser_history_visit_fts WHERE rowid=old.id;
        END;
        CREATE VIRTUAL TABLE IF NOT EXISTS browser_history_fts USING fts5(terms,prefix='2 3 4');
        CREATE TRIGGER IF NOT EXISTS browser_history_url_delete AFTER DELETE ON browser_history_url BEGIN
            DELETE FROM browser_history_fts WHERE rowid=old.id;
        END;")
        .map_err(AppStorageError::sqlite)
}

pub(in crate::gateway::application) fn upgrade(db: &mut Connection) -> Result<(), AppStorageError> {
    const SQL: fn(rusqlite::Error) -> AppStorageError = AppStorageError::sqlite;
    db.execute_batch(
        "CREATE INDEX IF NOT EXISTS browser_history_url_own_latest
           ON browser_history_url(own_last_visit DESC) WHERE own_last_visit IS NOT NULL;
         CREATE INDEX IF NOT EXISTS browser_history_url_own_visits
           ON browser_history_url(own_visits DESC,own_last_visit DESC) WHERE own_visits>1;
         CREATE TABLE IF NOT EXISTS browser_found_links(
           message_id TEXT REFERENCES messages(id) ON DELETE CASCADE,
           position INTEGER,chat_id TEXT REFERENCES chats(id) ON DELETE CASCADE,
           url TEXT,label TEXT,note TEXT,created_at INTEGER,PRIMARY KEY(message_id,position)
         ) WITHOUT ROWID;
         CREATE INDEX IF NOT EXISTS browser_found_links_time ON browser_found_links(created_at DESC);
         CREATE INDEX IF NOT EXISTS browser_found_links_chat ON browser_found_links(chat_id);
         CREATE TABLE IF NOT EXISTS browser_history_migration(version INTEGER PRIMARY KEY);",
    ).map_err(SQL)?;
    if db
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM browser_history_migration WHERE version=1)",
            [],
            |r| r.get(0),
        )
        .map_err(SQL)?
    {
        return Ok(());
    }
    let tx = db.savepoint().map_err(SQL)?;
    tx.execute_batch(
        "WITH own(url,visits,last_visit) AS (
            SELECT url,count(*),max(visited_at) FROM browser_history WHERE tab_kind='mine' GROUP BY url
         )
         UPDATE browser_history_url AS summary SET own_visits=own.visits,own_last_visit=own.last_visit
         FROM own WHERE summary.url=own.url;",
    ).map_err(SQL)?;
    super::found::backfill(&tx)?;
    tx.execute(
        "INSERT INTO browser_history_migration(version) VALUES(1)",
        [],
    )
    .map_err(SQL)?;
    tx.commit().map_err(SQL)
}
