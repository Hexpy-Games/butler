//! Turn-scoped attachment prompt projection with bounded blocking reads.

mod clip;
mod project_source;
mod read;

use parking_lot::Mutex;
use std::path::PathBuf;
use std::sync::Arc;

use tokio::sync::{Semaphore, oneshot};
use tokio_util::task::TaskTracker;

use butler_core::json::outside_line;
use butler_models::models::{NotInlined, attachment_entry};
use butler_turn::btcc::{AttachmentKind, AttachmentRef};
use serde_json::Value;

use super::{ContextError, ContextResult};
use crate::context::ContextCode;

pub struct AttachmentContext {
    butler_data: PathBuf,
    permits: Arc<Semaphore>,
    jobs: TaskTracker,
    closing: Mutex<bool>,
}

impl AttachmentContext {
    pub fn new(butler_data: PathBuf) -> Self {
        Self {
            butler_data,
            permits: Arc::new(Semaphore::new(2)),
            jobs: TaskTracker::new(),
            closing: Mutex::new(false),
        }
    }

    pub async fn render(
        &self,
        attachments: &[AttachmentRef],
        title: &str,
    ) -> ContextResult<String> {
        let attachments: Vec<_> = attachments
            .iter()
            .filter(|attachment| !attachment.id.is_empty())
            .take(12)
            .cloned()
            .collect();
        if attachments.is_empty() {
            return Ok(String::new());
        }
        let permit = self
            .permits
            .clone()
            .acquire_owned()
            .await
            .map_err(|source| {
                ContextError::new(ContextCode::Closed, "Attachment context reader is closing")
                    .with_source(source)
            })?;
        let butler_data = self.butler_data.clone();
        let title = title.to_owned();
        let (sender, receiver) = oneshot::channel();
        {
            let closing = self.closing.lock();
            if *closing {
                return Err(ContextError::new(
                    ContextCode::Closed,
                    "Attachment context reader is closing",
                ));
            }
            self.jobs.spawn(async move {
                let result = tokio::task::spawn_blocking(move || {
                    let _permit = permit;
                    render_now(&attachments, &butler_data, &title)
                })
                .await
                .map_err(|error| {
                    ContextError::new(ContextCode::AttachmentJoinFailed, error.to_string())
                        .with_source(error)
                });
                let _ = sender.send(result);
            });
        }
        receiver.await.map_err(|source| {
            ContextError::new(
                ContextCode::AttachmentCompletionLost,
                "Attachment context read lost",
            )
            .with_source(source)
        })?
    }

    /// Read only an App-admitted snapshot identity, with the same bounded job
    /// owner and close barrier used for attachment prompt reads.
    pub async fn read_project_source(
        &self,
        file_id: String,
        size_bytes: u64,
        sha256: String,
    ) -> ContextResult<Vec<u8>> {
        let permit = self
            .permits
            .clone()
            .acquire_owned()
            .await
            .map_err(|source| {
                ContextError::new(ContextCode::Closed, "Attachment context reader is closing")
                    .with_source(source)
            })?;
        let data = self.butler_data.clone();
        let (sender, receiver) = oneshot::channel();
        {
            let closing = self.closing.lock();
            if *closing {
                return Err(ContextError::new(
                    ContextCode::Closed,
                    "Attachment context reader is closing",
                ));
            }
            self.jobs.spawn(async move {
                let result = tokio::task::spawn_blocking(move || {
                    let _permit = permit;
                    project_source::read(&data, &file_id, size_bytes, &sha256)
                })
                .await
                .map_err(|error| {
                    ContextError::new(ContextCode::AttachmentJoinFailed, error.to_string())
                        .with_source(error)
                })
                .and_then(|result| result);
                let _ = sender.send(result);
            });
        }
        receiver.await.map_err(|source| {
            ContextError::new(
                ContextCode::AttachmentCompletionLost,
                "Project source read lost",
            )
            .with_source(source)
        })?
    }

    pub async fn close(&self) -> ContextResult<()> {
        {
            let mut closing = self.closing.lock();
            *closing = true;
            self.permits.close();
            self.jobs.close();
        }
        self.jobs.wait().await;
        Ok(())
    }
}

fn render_now(attachments: &[AttachmentRef], butler_data: &std::path::Path, title: &str) -> String {
    let mut entries = Vec::with_capacity(attachments.len());
    let mut remaining = 60_000usize;
    let mut has_text = false;
    let mut has_not_inlined_path = false;
    let mut has_full_text_path = false;
    for (index, a) in attachments.iter().enumerate() {
        let path = read::attachment_file_path(a, butler_data);
        let mut entry = attachment_entry(a, index, path.as_deref());
        let content = if a.kind == AttachmentKind::Image {
            read::Content::Skip
        } else if remaining == 0 {
            read::Content::NotInlined(NotInlined::Budget)
        } else {
            read::attachment_content(a, butler_data, 24_000.min(remaining))
        };
        match content {
            read::Content::Inline(text) => {
                remaining = remaining.saturating_sub(text.encode_utf16().count());
                entry.insert("text".into(), text.into());
                has_text = true;
            }
            read::Content::Preview {
                full_text_path,
                text,
            } => {
                remaining = remaining.saturating_sub(text.encode_utf16().count());
                entry.insert(
                    "full_text_path".into(),
                    full_text_path.display().to_string().into(),
                );
                entry.insert("text".into(), text.into());
                has_full_text_path = true;
            }
            read::Content::NotInlined(reason) => {
                entry.insert("not_inlined".into(), reason.reason().into());
                has_not_inlined_path |= path.is_some();
            }
            read::Content::Skip => {}
        }
        entries.push(Value::Object(entry));
    }
    let files = outside_line(
        "the files attached to this message (names and text)",
        &Value::Array(entries),
    );
    let mut section = format!("## {title}\n{files}");
    if has_text {
        section.push_str("\nFor a file without `full_text_path`, `text` is the file's own text, with line breaks written as \\n. Answer from it; read the file again only when `text` is absent or shortened.");
    }
    if has_not_inlined_path {
        section.push_str("\nA file with `not_inlined` has no text here. If the request needs it, read or convert the file at its `path` with your tools.");
    }
    if has_full_text_path {
        section.push_str("\nFor a file with `full_text_path`, `text` may be shortened; the full text is at that path.");
    }
    section
}
