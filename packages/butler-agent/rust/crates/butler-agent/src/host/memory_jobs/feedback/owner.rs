use butler_memory::cognition::{
    FeedbackStore, LessonFile, OwnerChange, owner_change, owner_export, owner_view, scope_key,
};
use serde_json::Value;
use tokio::task::spawn_blocking;

use super::{FeedbackLoop, enabled, stage2::append_events};

impl FeedbackLoop {
    pub(in crate::host) async fn lessons(&self) -> Vec<Value> {
        let data_root = self.data_root.clone();
        let paths = self.paths.clone();
        let result = spawn_blocking(move || {
            if !enabled(&data_root).0 {
                return Ok(Vec::new());
            }
            match FeedbackStore::open(&data_root, &paths)? {
                Some(store) => owner_view(&store),
                None => Ok(Vec::new()),
            }
        })
        .await;
        let code = match result {
            Ok(Ok(rows)) => return rows,
            Ok(Err(error)) => error.code(),
            Err(_) => "memory_feedback_failed",
        };
        butler_core::diagnostic!("{}", code);
        Vec::new()
    }

    pub(in crate::host) async fn export(&self) -> Result<Value, &'static str> {
        let data_root = self.data_root.clone();
        let paths = self.paths.clone();
        spawn_blocking(move || {
            let store = FeedbackStore::open(&data_root, &paths)
                .map_err(|_| "failed")?
                .ok_or("locked")?;
            owner_export(&store).map_err(|error| match error.code() {
                "memory_feedback_locked" => "locked",
                _ => "failed",
            })
        })
        .await
        .map_err(|_| "failed")?
    }

    pub(in crate::host) async fn change(
        &self,
        scope: String,
        id: String,
        change: OwnerChange,
        now: String,
    ) -> Result<(), &'static str> {
        let scope = scope_key(Some(&scope)).ok_or("lesson_unknown")?;
        let data_root = self.data_root.clone();
        let paths = self.paths.clone();
        let lock = self.lock.clone();
        spawn_blocking(move || {
            let store = FeedbackStore::open(&data_root, &paths)
                .map_err(|_| "failed")?
                .ok_or("locked")?;
            let _guard = lock.lock().map_err(|_| "failed")?;
            let rel = format!("lessons/{scope}.json");
            let mut file: LessonFile = store
                .read_json(&rel)
                .map_err(|_| "failed")?
                .ok_or("lesson_unknown")?;
            let event = owner_change(&mut file, &id, change, &now)?;
            store.write_json(&rel, &file).map_err(|_| "failed")?;
            append_events(&store, &now[..7], vec![event]).map_err(|_| "failed")
        })
        .await
        .map_err(|_| "failed")?
    }
}
