use std::collections::BTreeSet;

use butler_memory::cognition::{
    FeedbackStore, LessonFile, owner_delete, owner_export, owner_view, purge_feedback, scope_key,
};
use serde_json::Value;
use tokio::task::spawn_blocking;

use crate::host::HostError;

use super::{FeedbackLoop, enabled, failure, stage2::append_events};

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

    /// Removes what the requests of a deleted conversation left behind.
    pub(in crate::host) async fn purge(&self, messages: BTreeSet<String>) -> Result<(), HostError> {
        let data_root = self.data_root.clone();
        let paths = self.paths.clone();
        let lock = self.lock.clone();
        spawn_blocking(move || {
            if !paths
                .feedback_root(&data_root)
                .try_exists()
                .map_err(failure)?
            {
                return Ok(());
            }
            // A locked vault keeps the files unreadable, so the purge must wait.
            let store = FeedbackStore::open(&data_root, &paths)
                .map_err(failure)?
                .ok_or("feedback_locked")?;
            let _guard = lock.lock().map_err(|_| "feedback_lock_failed")?;
            purge_feedback(&store, &messages).map_err(failure)
        })
        .await
        .map_err(failure)?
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

    pub(in crate::host) async fn delete(
        &self,
        scope: String,
        id: String,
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
            let event = owner_delete(&mut file, &id, &now)?;
            store.write_json(&rel, &file).map_err(|_| "failed")?;
            append_events(&store, &now[..7], vec![event]).map_err(|_| "failed")
        })
        .await
        .map_err(|_| "failed")?
    }
}
