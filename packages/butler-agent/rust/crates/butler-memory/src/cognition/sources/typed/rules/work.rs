use super::{CognitionResult, failure_source};
use crate::cognition::{FileState, file_state};
use parking_lot::Mutex;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::LazyLock,
    time::{Duration, Instant},
};

pub(super) enum Drain {
    Inline,
    Direct,
    Consumer,
}

#[derive(Clone, Default)]
pub(super) struct Retry {
    failures: u32,
    at: Option<Instant>,
    seen: FileState,
    fresh: bool,
}

static WORK: LazyLock<Mutex<HashMap<PathBuf, Retry>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

pub(super) fn arm(root: &Path) {
    WORK.lock().entry(root.to_owned()).or_default();
}

pub(super) fn arm_new(root: &Path) {
    WORK.lock().insert(
        root.to_owned(),
        Retry {
            fresh: true,
            ..Retry::default()
        },
    );
}

pub(super) fn armed(root: &Path) -> bool {
    WORK.lock().contains_key(root)
}

pub(super) fn arm_pending(root: &Path) -> CognitionResult<()> {
    if root
        .join("pending.json")
        .try_exists()
        .map_err(failure_source)?
    {
        arm(root);
    }
    Ok(())
}

pub(super) fn take(root: &Path) -> Option<Retry> {
    WORK.lock().remove(root)
}

pub(super) fn take_due(root: &Path) -> Option<Retry> {
    let retry = WORK.lock().get(root)?.clone();
    if retry.at.is_some_and(|at| at > Instant::now())
        && retry.seen == file_state::read(&[root.to_owned()])
    {
        return None;
    }
    let mut work = WORK.lock();
    if work.get(root)?.at != retry.at {
        return None;
    }
    work.remove(root)
}

pub(super) fn due(root: &Path) {
    if let Some(retry) = WORK.lock().get_mut(root) {
        retry.at = None;
    }
}

pub(super) fn put_back(root: &Path, mut retry: Retry) {
    retry.at = None;
    settle(root, retry);
}

pub(super) fn postpone(root: &Path, mut retry: Retry, busy: bool) {
    let delay = if busy {
        // A held write lease only delays the attempt.
        Duration::from_secs(5)
    } else {
        retry.failures = retry.failures.saturating_add(1);
        Duration::from_secs(1_u64 << (retry.failures - 1).min(10)).min(Duration::from_mins(15))
    };
    retry.at = Some(Instant::now() + delay);
    // Include the failed attempt's own writes.
    retry.seen = file_state::read(&[root.to_owned()]);
    settle(root, retry);
}

fn settle(root: &Path, mut retry: Retry) {
    retry.fresh = false;
    let mut work = WORK.lock();
    if work.get(root).is_none_or(|stored| !stored.fresh) {
        work.insert(root.to_owned(), retry);
    }
}

pub(super) fn retry_in(root: &Path) -> Option<Duration> {
    let work = WORK.lock();
    let retry = work.get(root)?;
    let at = retry.at?;
    Some(at.saturating_duration_since(Instant::now()))
}
