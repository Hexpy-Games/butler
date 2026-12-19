//! Observe scoped commands without scanning workspace contents or rolling changes back.
use super::*;
use butler_platform::command_sandbox::CommandChanges;

pub(crate) struct TaskWriteSnapshot {
    generated: artifacts::Snapshot,
    git: Option<registered_artifacts::GitSnapshot>,
    changes: Vec<(PathBuf, Option<CommandChanges>)>,
}

impl GuidedCommand {
    pub(crate) async fn task_write_snapshot(
        &self,
        workspace: &Path,
        data: &Path,
        mut changes: Vec<(PathBuf, Option<CommandChanges>)>,
    ) -> Result<TaskWriteSnapshot, BtccError> {
        let root = workspace.to_path_buf();
        let artifacts = data.join("artifacts/generated");
        let changes = self
            .jobs
            .run(move || {
                if changes.is_empty() {
                    changes.push((root.clone(), CommandChanges::watch(&root).ok()));
                    if !artifacts.starts_with(&root) {
                        let _ = std::fs::create_dir_all(&artifacts);
                        changes.push((artifacts.clone(), CommandChanges::watch(&artifacts).ok()));
                    }
                }
                for watch in changes.iter_mut().filter_map(|(_, watch)| watch.as_mut()) {
                    watch.begin();
                }
                changes
            })
            .await?;
        let (generated, git) = self.scope_snapshot(workspace, data).await?;
        Ok(TaskWriteSnapshot {
            generated,
            git,
            changes,
        })
    }

    async fn scope_snapshot(
        &self,
        workspace: &Path,
        data: &Path,
    ) -> Result<
        (
            artifacts::Snapshot,
            Option<registered_artifacts::GitSnapshot>,
        ),
        BtccError,
    > {
        let data = data.to_path_buf();
        let generated = self
            .jobs
            .run(move || {
                let inventory = butler_platform::secure_fs::SecretInventory::cached(&data);
                artifacts::snapshot(&data, &inventory)
            })
            .await?;
        let git = registered_artifacts::snapshot(
            &self.commands,
            workspace,
            self.host_environment.clone(),
            CancellationToken::new(),
        )
        .await;
        Ok((generated, git))
    }

    pub(crate) async fn task_write_errors(
        &self,
        mut before: TaskWriteSnapshot,
        workspace: &Path,
        data: &Path,
        scopes: &[String],
    ) -> Result<(Vec<String>, Vec<(PathBuf, Option<CommandChanges>)>), BtccError> {
        let (after, git) = self.scope_snapshot(workspace, data).await?;
        let mut paths = artifacts::changed(&before.generated, &after)
            .into_iter()
            .map(|p| data.join(p))
            .collect::<Vec<_>>();
        if let (Some(before), Some(after)) = (&before.git, &git) {
            paths.extend(
                registered_artifacts::changed_paths(before, after)
                    .into_iter()
                    .map(|p| workspace.join(p)),
            );
        }
        let workspace = workspace.to_path_buf();
        let data = data.to_path_buf();
        let scopes = scopes.to_vec();
        self.jobs
            .run(move || {
                let mut complete = true;
                for (root, watch) in &mut before.changes {
                    if let Some(changes) = watch.as_mut().map(CommandChanges::finish) {
                        complete &= changes.complete;
                        paths.extend(changes.paths.into_iter().map(|p| root.join(p)));
                    } else {
                        complete = false;
                    }
                }
                paths.retain(|path| {
                    !runtime_owned(path, &data) && !inside(path, &workspace, &scopes)
                });
                paths.sort();
                paths.dedup();
                let mut errors = grouped(paths, &workspace, &data);
                if !complete {
                    errors.push(
                        "error: task_scope_write workspace change observation was incomplete"
                            .into(),
                    );
                }
                errors.sort();
                (errors, before.changes)
            })
            .await
    }
}

fn grouped(paths: Vec<PathBuf>, workspace: &Path, data: &Path) -> Vec<String> {
    let mut folders = HashMap::<PathBuf, (usize, usize)>::new();
    for path in paths {
        let root = if path.starts_with(workspace) {
            workspace
        } else {
            data
        };
        let Ok(relative) = path.strip_prefix(root) else {
            continue;
        };
        let mut parts = relative.components();
        let Some(first) = parts.next() else { continue };
        let key = if parts.next().is_some() {
            root.join(first)
        } else {
            root.to_path_buf()
        };
        let (left, removed) = folders.entry(key).or_default();
        if std::fs::symlink_metadata(path).is_ok() {
            *left += 1;
        } else {
            *removed += 1;
        }
    }
    folders
        .into_iter()
        .map(|(folder, (left, removed))| {
            let n = left + removed;
            format!(
                "error: task_scope_write observed outside Task paths during run_command: {} ({n} paths: {left} left, {removed} removed)",
                folder.display()
            )
        })
        .collect()
}

fn inside(path: &Path, workspace: &Path, scopes: &[String]) -> bool {
    let Ok(relative) = path.strip_prefix(workspace) else {
        return false;
    };
    let Some(path) = butler_turn::btcc::task_path(&relative.to_string_lossy()) else {
        return false;
    };
    scopes
        .iter()
        .any(|scope| butler_turn::btcc::task_path_contains(scope, &path))
}

/// Runtime stores produce their own writes independently of a command. User
/// files in session worktrees and generated artifacts remain observable.
fn runtime_owned(path: &Path, data: &Path) -> bool {
    let Ok(relative) = path.strip_prefix(data) else {
        return false;
    };
    if relative.starts_with("artifacts/generated")
        || relative.starts_with(butler_platform::data_paths::WORKTREES)
    {
        return false;
    }
    let Some(first) = relative.components().next() else {
        return false;
    };
    relative.starts_with(butler_platform::data_paths::LOGS)
        || butler_platform::data_paths::OWNED_PATHS
            .iter()
            .any(|owned| Path::new(owned).components().next() == Some(first))
}
