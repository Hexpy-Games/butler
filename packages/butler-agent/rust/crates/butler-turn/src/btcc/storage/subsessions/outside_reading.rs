use super::{SqliteSubsessionRepository, StorageError};
use butler_canon::store::below_sql;
use rusqlite::OptionalExtension;

impl SqliteSubsessionRepository {
    /// Whether `session` or a session below it read outside content.
    pub(crate) async fn read_outside(&self, session: String) -> Result<bool, StorageError> {
        self.storage.read(move |db| {
            db.query_row(&format!(
                "{} SELECT EXISTS(SELECT 1 FROM below CROSS JOIN btcc_turns o ON o.session_id=below.id
                 WHERE EXISTS(SELECT 1 FROM btcc_guided_tool_calls c WHERE c.turn_id=o.turn_id AND c.external_content=1)
                 OR json_array_length(o.context_json,'$.attachments')>0
                 OR json_extract(o.context_json,'$.messageOrigin')='command_event')", below_sql("?1")),
                [session], |row| row.get(0),
            ).map_err(StorageError::sqlite)
        }).await
    }

    /// The stored web and browser calls made in `session` or below it: (tool name, arguments JSON, result JSON).
    pub(crate) async fn outside_calls(
        &self,
        session: String,
    ) -> Result<Vec<(String, String, String)>, StorageError> {
        self.storage.read(move |db| {
            let sql = format!(
                r"{} SELECT c.tool_name,c.arguments_json,c.result_json FROM below CROSS JOIN btcc_turns o ON o.session_id=below.id
                 CROSS JOIN btcc_guided_tool_calls c ON c.turn_id=o.turn_id
                 WHERE c.external_content=1 AND c.result_json IS NOT NULL
                 AND (c.tool_name IN ('web_search','web_read','browser_read') OR c.tool_name LIKE 'browser\_%' ESCAPE '\')",
                below_sql("?1")
            );
            let mut query = db.prepare_cached(&sql).map_err(StorageError::sqlite)?;
            query.query_map([session], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
                .map_err(StorageError::sqlite)?
                .collect::<rusqlite::Result<_>>()
                .map_err(StorageError::sqlite)
        }).await
    }

    /// The child session a stored result belongs to.
    pub(crate) async fn result_child(
        &self,
        result: String,
    ) -> Result<Option<String>, StorageError> {
        self.storage
            .read(move |db| {
                db.query_row(
                    "SELECT r.child_session_id FROM btcc_steward_results s
                 JOIN btcc_session_relations r ON r.relation_id=s.relation_id WHERE s.result_id=?1",
                    [result],
                    |row| row.get(0),
                )
                .optional()
                .map_err(StorageError::sqlite)
            })
            .await
    }

    /// The child sessions of Tasks `tasks`.
    pub(crate) async fn task_children(
        &self,
        tasks: Vec<String>,
    ) -> Result<Vec<String>, StorageError> {
        self.storage
            .read(move |db| {
                let mut query = db
                    .prepare_cached(
                        "SELECT r.child_session_id FROM btcc_work_tasks t
                 JOIN btcc_session_relations r ON r.relation_id=t.relation_id WHERE t.task_id=?1",
                    )
                    .map_err(StorageError::sqlite)?;
                let mut children = Vec::new();
                for task in tasks {
                    if let Some(child) = query
                        .query_row([task], |row| row.get(0))
                        .optional()
                        .map_err(StorageError::sqlite)?
                    {
                        children.push(child);
                    }
                }
                Ok(children)
            })
            .await
    }
}
