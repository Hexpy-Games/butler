//! Visits and their search summaries on the existing App SQLite owner lane.
pub(in crate::gateway::application) mod found;
mod icons;
mod indexing;
mod query;
mod records;
pub(super) mod schema;
mod start;
use super::super::{AppApplication, AppStorageError, app_error};
use crate::gateway::ApplicationFuture;
use serde_json::Value;

#[derive(Clone, Default)]
pub struct AppHistoryQuery {
    pub search: String,
    pub cursor: String,
    pub since: Option<i64>,
    pub until: Option<i64>,
    pub butler_only: bool,
    pub limit: usize,
}
pub enum AppHistoryCommand {
    Record(Vec<Value>),
    UndoImport(String),
    Page(AppHistoryQuery),
    Suggestions(String),
    Frequent(usize),
    RecentPages(usize),
    Found {
        limit: usize,
        exclude: Option<String>,
    },
    Preview(i64),
    MayFetchIcon {
        host: String,
        turn: Option<String>,
    },
    Delete(Vec<i64>),
    DeleteUrl(String),
    Clear {
        since: Option<i64>,
        until: i64,
        butler_only: bool,
    },
}
/// Removes one page of a deleted conversation's visits; returns how many.
pub(in crate::gateway::application) fn delete_conversation_visits(
    db: &mut rusqlite::Connection,
    conversation: &str,
) -> Result<usize, AppStorageError> {
    let tx = db.savepoint().map_err(AppStorageError::sqlite)?;
    let ids = tx
        .prepare("SELECT id FROM browser_history WHERE conversation_id=?1 LIMIT 256")
        .map_err(AppStorageError::sqlite)?
        .query_map([conversation], |row| row.get(0))
        .map_err(AppStorageError::sqlite)?
        .collect::<Result<Vec<i64>, _>>()
        .map_err(AppStorageError::sqlite)?;
    records::delete_ids(&tx, &ids)?;
    tx.commit().map_err(AppStorageError::sqlite)?;
    Ok(ids.len())
}

impl AppApplication {
    pub(in crate::gateway::application) fn history_owned(
        &self,
        command: AppHistoryCommand,
    ) -> ApplicationFuture<Value> {
        let this = self.clone_handle();
        Box::pin(async move {
            match command {
                AppHistoryCommand::Page(q) => {
                    this.storage.read(move |db| query::page(db, &q)).await
                }
                AppHistoryCommand::Suggestions(q) => {
                    this.storage
                        .read(move |db| query::suggestions(db, &q))
                        .await
                }
                AppHistoryCommand::Frequent(limit) => {
                    this.storage
                        .read(move |db| start::frequent(db, limit))
                        .await
                }
                AppHistoryCommand::RecentPages(limit) => {
                    this.storage.read(move |db| start::recent(db, limit)).await
                }
                AppHistoryCommand::Found { limit, exclude } => {
                    this.storage
                        .read(move |db| found::list(db, limit, exclude.as_deref()))
                        .await
                }
                AppHistoryCommand::Preview(id) => {
                    this.storage.read(move |db| start::preview(db, id)).await
                }
                AppHistoryCommand::MayFetchIcon { host, turn } => {
                    this.storage
                        .read(move |db| icons::may_fetch(db, &host, turn.as_deref()))
                        .await
                }
                mutation => {
                    this.storage
                        .execute(move |db| {
                            let tx = db.savepoint().map_err(AppStorageError::sqlite)?;
                            let result = match mutation {
                                AppHistoryCommand::Record(visits) => records::record(&tx, &visits),
                                AppHistoryCommand::UndoImport(run) => {
                                    records::undo_import(&tx, &run)
                                }
                                AppHistoryCommand::Delete(ids) => records::delete_ids(&tx, &ids),
                                AppHistoryCommand::DeleteUrl(url) => records::delete_url(&tx, &url),
                                AppHistoryCommand::Clear {
                                    since,
                                    until,
                                    butler_only,
                                } => records::clear(&tx, since, until, butler_only),
                                AppHistoryCommand::Frequent(limit) => start::frequent(&tx, limit),
                                AppHistoryCommand::RecentPages(limit) => start::recent(&tx, limit),
                                AppHistoryCommand::Found { limit, exclude } => {
                                    found::list(&tx, limit, exclude.as_deref())
                                }
                                AppHistoryCommand::Preview(id) => start::preview(&tx, id),
                                AppHistoryCommand::MayFetchIcon { host, turn } => {
                                    icons::may_fetch(&tx, &host, turn.as_deref())
                                }
                                AppHistoryCommand::Page(q) => query::page(&tx, &q),
                                AppHistoryCommand::Suggestions(q) => query::suggestions(&tx, &q),
                            }?;
                            tx.commit().map_err(AppStorageError::sqlite)?;
                            Ok(result)
                        })
                        .await
                }
            }
            .map_err(app_error)
        })
    }
}
