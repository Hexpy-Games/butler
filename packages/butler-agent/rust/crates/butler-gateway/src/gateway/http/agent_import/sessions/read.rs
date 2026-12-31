use std::{
    collections::{BTreeMap, HashSet},
    fs::File,
    io::{self, Read, Seek, SeekFrom},
    ops::ControlFlow,
    time::{Duration, SystemTime},
};

use butler_platform::{
    agent_homes,
    agent_sessions::{self, SessionFile},
};
use butler_runtime::agent_import::{
    MAX_CONFIG_BYTES,
    claude_sessions::{self, Description, Record, Turn},
};
use butler_turn::conversation::OutsideTurn;
use serde_json::{Value, json};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::gateway::AppApplication;

use super::super::blocking;
use super::{HttpError, SOURCE};

const MAX_FILE_BYTES: u64 = 1024 * 1024 * 1024;

pub(super) async fn list(app: &AppApplication, days: u64) -> Result<Value, HttpError> {
    let known: HashSet<_> = app
        .known_session_import_ids(SOURCE.key().into())
        .await?
        .into_iter()
        .collect();
    let sessions = blocking(move || {
        let now = SystemTime::now();
        let mut files = agent_sessions::list();
        files.retain(|file| {
            days == 0
                || now.duration_since(file.modified).unwrap_or_default()
                    <= Duration::from_secs(days * 86_400)
        });
        files.sort_unstable_by(|a, b| b.modified.cmp(&a.modified).then_with(|| a.id.cmp(&b.id)));
        files
            .into_iter()
            .filter_map(|file| {
                let (_, _, mut description) = describe(&file)?;
                description.last_at.get_or_insert_with(|| {
                    butler_core::js_date::iso_from_system_time(file.modified)
                });
                Some((file.id, description))
            })
            .collect::<Vec<_>>()
    })
    .await?;
    let mut folders = BTreeMap::new();
    let mut conversations = Vec::new();
    for (id, desc) in sessions {
        if let Some(path) = &desc.cwd
            && !folders.contains_key(path)
        {
            let project = match app.session_import_project(path.clone()).await? {
                Some((_, Some(_))) => "existing",
                Some((_, None)) => "new",
                None => "none",
            };
            folders.insert(path.clone(), project);
        }
        conversations.push(json!({
            "id": id, "title": desc.title, "cwd": desc.cwd, "first_at": desc.first_at,
            "last_at": desc.last_at, "imported": known.contains(&id),
        }));
    }
    let folders: Vec<_> = folders
        .into_iter()
        .map(|(path, project)| json!({"path": path, "project": project}))
        .collect();
    Ok(json!({ "conversations": conversations, "folders": folders }))
}

pub(super) fn describe(file: &SessionFile) -> Option<(File, u64, Description)> {
    let source = butler_platform::secure_fs::open_read_no_follow(&file.path).ok()?;
    let metadata = source.metadata().ok()?;
    let len = metadata.len();
    if !metadata.is_file() || len > MAX_FILE_BYTES {
        return None;
    }
    let desc = claude_sessions::describe(&source, len).ok()??;
    Some((source, len, desc))
}

pub(super) fn batches(
    file: File,
    len: u64,
    stop: &CancellationToken,
    sender: &mpsc::Sender<Vec<OutsideTurn>>,
) -> io::Result<Record> {
    let mut batch = Vec::new();
    let mut bytes = 0;
    let record =
        claude_sessions::read(StoppableFile(file, stop.clone()), len, &mut |turn: Turn| {
            let size = turn.user.len() + turn.assistant.len();
            if !batch.is_empty() && (batch.len() == 16 || bytes + size > 64 * 1024) {
                if sender.blocking_send(std::mem::take(&mut batch)).is_err() {
                    return ControlFlow::Break(());
                }
                bytes = 0;
            }
            bytes += size;
            batch.push(OutsideTurn {
                id: format!("turn-{}", uuid::Uuid::new_v4()),
                user: turn.user,
                assistant: turn.assistant,
                started_at: turn.started_at,
                completed_at: turn.completed_at,
            });
            ControlFlow::Continue(())
        })?;
    if !batch.is_empty() && !stop.is_cancelled() {
        let _ = sender.blocking_send(batch);
    }
    Ok(record)
}

struct StoppableFile(File, CancellationToken);

impl Read for StoppableFile {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if self.1.is_cancelled() {
            return Err(io::Error::other("Import stopped"));
        }
        self.0.read(buffer)
    }
}

impl Seek for StoppableFile {
    fn seek(&mut self, from: SeekFrom) -> io::Result<u64> {
        if self.1.is_cancelled() {
            return Err(io::Error::other("Import stopped"));
        }
        self.0.seek(from)
    }
}

pub(super) fn settings_counts() -> (usize, usize) {
    let Some(settings) = agent_homes::import_account_dirs()
        .and_then(|dirs| {
            agent_homes::read_source(&dirs.home.join(".claude/settings.json"), MAX_CONFIG_BYTES)
                .ok()
                .flatten()
        })
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
    else {
        return (0, 0);
    };
    let hooks = settings["hooks"]
        .as_object()
        .into_iter()
        .flat_map(|events| events.values())
        .filter_map(Value::as_array)
        .flatten()
        .filter_map(|matcher| matcher["hooks"].as_array())
        .map(Vec::len)
        .sum();
    let rules = ["allow", "ask", "deny"]
        .into_iter()
        .filter_map(|kind| settings["permissions"][kind].as_array())
        .map(Vec::len)
        .sum();
    (hooks, rules)
}
