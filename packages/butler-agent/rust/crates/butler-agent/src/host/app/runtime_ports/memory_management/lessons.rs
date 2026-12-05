use super::{
    AppMemoryCommand, AppMemoryManagement, GatewayApplicationError, Value, encode, json,
    public_error,
};

impl AppMemoryManagement {
    pub(super) async fn lessons_digest(&self) -> Result<Value, GatewayApplicationError> {
        match self.daily.feedback().digest().await {
            Some(digest) => encode(digest),
            None => Ok(json!({})),
        }
    }

    pub(super) async fn lesson_command(
        &self,
        command: AppMemoryCommand,
    ) -> Result<Value, GatewayApplicationError> {
        let feedback = self.daily.feedback();
        match command {
            AppMemoryCommand::Lessons => Ok(json!({"items": feedback.lessons().await})),
            AppMemoryCommand::LessonsExport => feedback.export().await.map_err(lesson_error),
            AppMemoryCommand::DeleteLesson { scope, id } => {
                let now = self.clock.now_iso();
                feedback
                    .delete(scope, id, now)
                    .await
                    .map_err(lesson_error)?;
                Ok(json!({"ok": true}))
            }
            _ => Err(GatewayApplicationError::internal()),
        }
    }
}

fn lesson_error(code: &str) -> GatewayApplicationError {
    let (status, code) = match code {
        "lesson_unknown" => (404, "lesson_not_found"),
        "lesson_state" => (409, "lesson_conflict"),
        "locked" => (423, "memory_feedback_locked"),
        _ => return GatewayApplicationError::internal(),
    };
    public_error(status, code, "Lesson operation unavailable.")
}
