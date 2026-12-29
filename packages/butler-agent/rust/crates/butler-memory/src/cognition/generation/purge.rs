//! Removes what deleted conversations alone put into any memory generation: the
//! graph rows, their vectors, hot cache entries and pages folded from them.
mod graph;
mod inputs;
mod vectors;

use std::{
    collections::{BTreeSet, HashSet},
    error::Error,
    fs, io,
    io::Write,
    path::{Path, PathBuf},
    sync::Arc,
};
use tokio_util::sync::CancellationToken;

use super::{
    MemoryGenerationTarget, active_memory_descriptor_exists, assert_mutation_authority,
    resolve_active_generation,
};
use crate::cognition::{
    CognitionCode, CognitionError, CognitionPathEnvironment, CognitionResult, StandingPage,
    ensure_data_authority, graph::GraphRepository,
};
use crate::coordination::{CognitionWriteCoordinator, CognitionWriteLease};
use butler_platform::fs_space;
use butler_platform::sqlite::{self, FtsErase};
use rusqlite::OpenFlags;

#[derive(Clone)]
struct Generation {
    root: PathBuf,
    graph: PathBuf,
}

/// Purges every generation under one write lease. Repeating it is safe: what is
/// still to be removed is recorded in each graph until it is gone. `true` when
/// a running extraction window still quotes them, so a later call must finish.
pub async fn purge_conversations(
    data_root: &Path,
    paths: &CognitionPathEnvironment,
    coordinator: Arc<CognitionWriteCoordinator>,
    conversations: BTreeSet<String>,
    cancellation: CancellationToken,
) -> CognitionResult<bool> {
    if discover(data_root, paths).await?.is_empty() {
        return Ok(false);
    }
    let lock = paths.consolidation_lock(data_root);
    let mut lease =
        super::stage::acquire(&coordinator, &lock, "conversation_purge", &cancellation).await?;
    let result = purge_leased(data_root, paths, &conversations, &mut lease, &cancellation).await;
    let succeeded = result.is_ok();
    let released = blocking(move || lease.release(succeeded).map_err(failed)).await;
    coordinator.invalidate_inventory();
    let (quoted, graphs) = result?;
    released?;
    // A reader can hold a WAL for seconds: no writer waits behind that.
    for graph in graphs {
        empty_wal(&graph).await?;
    }
    Ok(quoted)
}

/// Rewrites every unmarked graph. False while a running reply leaves one for later.
pub async fn rewrite_graphs<H: Send>(
    data_root: &Path,
    paths: &CognitionPathEnvironment,
    coordinator: Arc<CognitionWriteCoordinator>,
    hold: impl Fn() -> Option<H>,
    stop: &CancellationToken,
) -> CognitionResult<bool> {
    let lock = paths.consolidation_lock(data_root);
    let mut first_error = None;
    for Generation { graph, .. } in discover(data_root, paths).await? {
        match rewrite_graph(graph, &coordinator, &lock, &hold, stop).await {
            Ok(true) => {}
            Ok(false) => return Ok(false),
            Err(error) => {
                first_error.get_or_insert(error);
            }
        }
    }
    first_error.map_or(Ok(true), Err)
}

async fn rewrite_graph<H: Send>(
    graph: PathBuf,
    coordinator: &CognitionWriteCoordinator,
    lock: &Path,
    hold: &impl Fn() -> Option<H>,
    stop: &CancellationToken,
) -> CognitionResult<bool> {
    let path = graph.clone();
    let rewritten = blocking(move || {
        let db = sqlite::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(failed)?;
        sqlite::is_rewritten(&db).map_err(failed)
    })
    .await?;
    if rewritten {
        return Ok(true);
    }
    // Replies may run while we wait for the lease.
    let lease = super::stage::acquire(coordinator, lock, "graph_rewrite", stop).await?;
    let Some(held) = hold() else {
        blocking(move || lease.release(false).map_err(failed)).await?;
        return Ok(false);
    };
    let path = graph.clone();
    let stopped = stop.clone();
    let result = blocking(move || {
        sqlite::rewrite(path, fs_space::available_bytes, &stopped).map_err(failed)
    })
    .await;
    let succeeded = result.is_ok();
    let released = blocking(move || lease.release(succeeded).map_err(failed)).await;
    let path = result?;
    released?;
    // The first write may copy the log itself: no reply runs until that is over.
    let copied = sqlite::copy_back(path, stop).await.map_err(failed)?;
    drop(held);
    if copied {
        empty_wal(&graph).await?;
    }
    Ok(true)
}

async fn purge_leased(
    data_root: &Path,
    paths: &CognitionPathEnvironment,
    conversations: &BTreeSet<String>,
    lease: &mut CognitionWriteLease,
    cancellation: &CancellationToken,
) -> CognitionResult<(bool, Vec<PathBuf>)> {
    let lock = paths.consolidation_lock(data_root);
    let mut quoted = false;
    let mut graphs = Vec::new();
    let conversations = serde_json::to_string(conversations).map_err(failed)?;
    // Listed again: the set may have changed while the lease was awaited.
    for generation in discover(data_root, paths).await? {
        if cancellation.is_cancelled() {
            return Err(error(CognitionCode::MemoryOperationAborted));
        }
        let (path, ids, token) = (
            generation.graph.clone(),
            conversations.clone(),
            cancellation.clone(),
        );
        let pending = blocking(move || graph::prune(&path, &ids, &token)).await?;
        quoted |= pending.windows;
        // Every removal records 'cache', forgotten only after this, so a crash repeats it.
        if pending.cache {
            erase_terms(&generation.graph, (&mut *lease, &lock), cancellation).await?;
        }
        vectors::remove(&generation, &pending.vectors, cancellation).await?;
        let graph = generation.graph.clone();
        let (data_root, generation) = (data_root.to_owned(), generation.clone());
        blocking(move || finish(&data_root, &generation, &pending)).await?;
        graphs.push(graph);
    }
    Ok((quoted, graphs))
}

/// What removed episodes left in the search index, one step at a time.
async fn erase_terms(
    graph: &Path,
    (lease, lock): (&mut CognitionWriteLease, &Path),
    cancellation: &CancellationToken,
) -> CognitionResult<()> {
    let mut phase = FtsErase::Start;
    while phase != FtsErase::Done {
        if cancellation.is_cancelled() {
            return Err(error(CognitionCode::MemoryOperationAborted));
        }
        lease.assert_for_path(lock).map_err(failed)?;
        let path = graph.to_owned();
        phase = blocking(move || graph::erase_step(&path, phase)).await?;
    }
    Ok(())
}

async fn empty_wal(graph: &Path) -> CognitionResult<()> {
    let emptied = sqlite::retry_truncate_wal(|| {
        let path = graph.to_owned();
        blocking(move || graph::truncate(&path))
    })
    .await?;
    if !emptied {
        tracing::debug!("A memory graph WAL is left for a later checkpoint");
    }
    Ok(())
}

async fn discover(
    data_root: &Path,
    paths: &CognitionPathEnvironment,
) -> CognitionResult<Vec<Generation>> {
    let (data_root, paths) = (data_root.to_owned(), paths.clone());
    blocking(move || generations(&data_root, &paths)).await
}

/// The serving generation and every other one that holds a graph.
fn generations(
    data_root: &Path,
    paths: &CognitionPathEnvironment,
) -> CognitionResult<Vec<Generation>> {
    let mut found = Vec::new();
    if active_memory_descriptor_exists(data_root, paths)? {
        let active = resolve_active_generation(data_root, paths)?;
        let target = MemoryGenerationTarget::Active {
            expected_generation: active.generation_id.clone(),
        };
        assert_mutation_authority(data_root, paths, &target, &active)?;
        if active.graph_path.try_exists().map_err(failed)? {
            found.push(Generation {
                root: active.root,
                graph: active.graph_path,
            });
        }
    }
    let directory = paths.memory_root(data_root).join("generations");
    let entries = match fs::read_dir(directory) {
        Ok(entries) => Some(entries),
        Err(source) if source.kind() == io::ErrorKind::NotFound => None,
        Err(source) => return Err(failed(source)),
    };
    for entry in entries.into_iter().flatten() {
        let entry = entry.map_err(failed)?;
        let root = entry.path();
        let graph = root.join("graph.sqlite");
        if entry.file_type().map_err(failed)?.is_dir()
            && graph.is_file()
            && found.iter().all(|known| known.root != root)
        {
            found.push(Generation { root, graph });
        }
    }
    for generation in &found {
        ensure_data_authority(
            data_root,
            &[
                &generation.root,
                &generation.graph,
                &generation.root.join("butler.lance"),
                &generation.root.join("hot/cache.md"),
            ],
        )?;
    }
    Ok(found)
}

/// The file rewrites, each forgotten once done.
fn finish(
    data_root: &Path,
    generation: &Generation,
    pending: &graph::Pending,
) -> CognitionResult<()> {
    graph::done(&generation.graph, "vector", &pending.vectors)?;
    if pending.cache {
        rewrite_cache(generation)?;
        graph::done(&generation.graph, "cache", &[String::new()])?;
    }
    for project in &pending.pages {
        let page = if project.is_empty() {
            StandingPage::User
        } else {
            StandingPage::Project(project.clone())
        };
        let reader = GraphRepository::open_read_snapshot(&generation.graph)?;
        let discarded = crate::cognition::standing::discard_unbacked(
            data_root,
            &reader,
            &generation.root,
            &page,
        );
        reader.close()?;
        discarded?;
        graph::done(&generation.graph, "page", std::slice::from_ref(project))?;
    }
    Ok(())
}

/// Keeps only the entries of episodes that are still active.
fn rewrite_cache(generation: &Generation) -> CognitionResult<()> {
    let path = generation.root.join("hot/cache.md");
    let body = match fs::read_to_string(&path) {
        Ok(body) => body,
        Err(source) if source.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(source) => return Err(failed(source)),
    };
    let episodes: HashSet<String> = graph::active_episodes(&generation.graph)?;
    let body = super::cache::reset_body(&body, &episodes)?;
    butler_platform::secure_fs::replace_private(
        &path,
        |file| file.write_all(body.as_bytes()).map_err(failed),
        failed,
    )
}

async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> CognitionResult<T> + Send + 'static,
) -> CognitionResult<T> {
    tokio::task::spawn_blocking(work).await.map_err(failed)?
}

fn failed(source: impl Error + Send + Sync + 'static) -> CognitionError {
    error(CognitionCode::MemoryGraphUnavailable).with_source(source)
}

fn error(code: CognitionCode) -> CognitionError {
    CognitionError::new(code, code.as_str())
}
