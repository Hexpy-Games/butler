use rusqlite::OptionalExtension;
use serde_json::Value;

use super::super::{AppApplication, AppStorageError, GatewayApplicationError, app_error};

impl AppApplication {
    pub(super) async fn lesson_project_names(
        &self,
        mut view: Value,
    ) -> Result<Value, GatewayApplicationError> {
        self.storage
            .execute(move |db| {
                if let Some(rows) = view["items"].as_array_mut() {
                    for row in rows {
                        if let Some(scope) = row["scope"].as_str().filter(|scope| *scope != "general")
                        {
                            let name: Option<String> = db
                                .query_row(
                                    "SELECT display_name FROM projects WHERE id=?1 OR ledger_project_id=?1 LIMIT 1",
                                    [scope],
                                    |r| r.get(0),
                                )
                                .optional()
                                .map_err(AppStorageError::sqlite)?;
                            row["project_name"] = name.into();
                        }
                    }
                }
                Ok(view)
            })
            .await
            .map_err(app_error)
    }
}
