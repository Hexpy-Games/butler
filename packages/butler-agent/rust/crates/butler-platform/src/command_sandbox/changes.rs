//! Observe command changes without reading file contents.
use notify::{Event, EventKind, EventKindMask, RecommendedWatcher, RecursiveMode, Watcher};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

/// A native event subscription that can observe successive commands.
pub struct CommandChanges {
    watcher: RecommendedWatcher,
    events: Receiver<(Instant, notify::Result<Event>)>,
    root: PathBuf,
    /// Relative paths observed before the current command and still tracked as present.
    existing: BTreeSet<PathBuf>,
}

/// File changes observed while the command and its output were collected.
pub struct Changes {
    /// Paths relative to the watched workspace; directories are omitted.
    pub paths: Vec<PathBuf>,
    /// False on native gaps, errors or a closed event channel. A root other actors keep busy is not a gap.
    pub complete: bool,
}

impl CommandChanges {
    /// Subscribe to writes, metadata changes, creates, removes and renames below a root.
    pub fn watch(root: &Path) -> std::io::Result<Self> {
        let root = crate::secure_fs::canonicalize(root)?;
        let (sender, events) = channel();
        let watcher = RecommendedWatcher::new(
            move |event| {
                let _ = sender.send((Instant::now(), event));
            },
            notify::Config::default().with_event_kinds(
                EventKindMask::CREATE | EventKindMask::ALL_MODIFY | EventKindMask::REMOVE,
            ),
        )
        .map_err(std::io::Error::other)?;
        let mut changes = Self {
            watcher,
            events,
            root,
            existing: BTreeSet::new(),
        };
        changes
            .watcher
            .watch(&changes.root, RecursiveMode::Recursive)
            .map_err(std::io::Error::other)?;
        Ok(changes)
    }

    /// Record paths observed before the command starts, waiting up to 20 ms for quiet and 60 ms total.
    pub fn begin(&mut self) {
        let deadline = Instant::now() + Duration::from_millis(60);
        let mut complete = true;
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            let Ok((at, event)) = self
                .events
                .recv_timeout(remaining.min(Duration::from_millis(20)))
            else {
                break;
            };
            collect(event, &self.root, &mut complete, |path, kind| {
                if kind.is_remove() {
                    self.existing.remove(&path);
                } else {
                    self.existing.insert(path);
                }
            });
            if at > deadline {
                break;
            }
        }
    }

    /// Drain command events until 50 ms of quiet or 250 ms total, keeping the subscription active.
    pub fn finish(&mut self) -> Changes {
        let mut paths = BTreeSet::new();
        let mut created = BTreeSet::new();
        let mut complete = true;
        let deadline = Instant::now() + Duration::from_millis(250);
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            match self
                .events
                .recv_timeout(remaining.min(Duration::from_millis(50)))
            {
                Ok((at, event)) => {
                    collect(event, &self.root, &mut complete, |path, kind| {
                        if kind.is_create() && !paths.contains(&path) {
                            created.insert(path.clone());
                        }
                        paths.insert(path);
                    });
                    if at > deadline {
                        break;
                    }
                }
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => break,
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                    complete = false;
                    break;
                }
            }
        }
        paths.retain(|path| {
            !created.contains(path)
                || self.existing.contains(path)
                || std::fs::symlink_metadata(self.root.join(path)).is_ok()
        });
        for path in &paths {
            if std::fs::symlink_metadata(self.root.join(path)).is_ok() {
                self.existing.insert(path.clone());
            } else {
                self.existing.remove(path);
            }
        }
        Changes {
            paths: paths.into_iter().collect(),
            complete,
        }
    }
}

fn collect(
    event: notify::Result<Event>,
    root: &Path,
    complete: &mut bool,
    mut record: impl FnMut(PathBuf, EventKind),
) {
    let Ok(event) = event else {
        *complete = false;
        return;
    };
    if event.need_rescan() {
        *complete = false;
    }
    for path in event.paths {
        if std::fs::symlink_metadata(&path).is_ok_and(|m| m.is_dir()) {
            continue;
        }
        if let Ok(relative) = path.strip_prefix(root) {
            record(relative.to_path_buf(), event.kind);
        }
    }
}
