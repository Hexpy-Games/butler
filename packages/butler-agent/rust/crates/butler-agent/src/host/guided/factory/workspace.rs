use super::*;
type WorkspaceResolution = (
    PathBuf,
    Vec<Arc<butler_platform::secure_fs::RootPin>>,
    Arc<butler_platform::secure_fs::SecretInventory>,
);

/// A reference on the recovered path that keeps the stored folder consent.
pub(super) fn recovered(
    stored: &butler_turn::workspace::WorkspaceReference,
    path: &std::path::Path,
    inventory: Arc<butler_platform::secure_fs::SecretInventory>,
) -> butler_turn::workspace::WorkspaceReference {
    let reference = butler_turn::workspace::WorkspaceReference::new(path);
    reference.set_read_inventory(inventory);
    if let Some(consent) = stored.consent() {
        reference.set_consent(consent);
    }
    reference
}

impl GuidedTurnFactoryAdapter {
    /// Keep the model's policy root and tool reference on the same recovered path.
    pub(super) async fn resolved_workspace(
        &self,
        workspace: &butler_turn::workspace::WorkspaceReference,
        phase: &mut butler_turn::btcc::GuidedPhaseSelection,
    ) -> Result<WorkspaceResolution, BtccError> {
        let path = workspace.get().map_err(|e| error(e.code()))?;
        let path =
            tokio::task::spawn_blocking(move || butler_platform::secure_fs::canonicalize(path))
                .await
                .map_err(|_| error("workspace_unavailable"))?
                .map_err(|_| error("workspace_unavailable"))?;
        phase.execution_policy.workspace_path = path.to_string_lossy().into_owned();
        let data = self.butler_data.clone();
        let inventory = tokio::task::spawn_blocking(move || {
            butler_platform::secure_fs::SecretInventory::cached(&data).for_turn()
        })
        .await
        .map_err(|_| error("workspace_unavailable"))?;
        let sandbox_on = matches!(
            butler_gateway::gateway::command_sandbox_enabled(
                self.monitoring.app_database_path.clone()
            )
            .await,
            Ok(true)
        ) && tokio::task::spawn_blocking(
            butler_platform::command_sandbox::project_write_available,
        )
        .await
        .unwrap_or(false);
        let mut root_pins = Vec::new();
        if phase.execution_policy.access_mode != butler_turn::btcc::AccessMode::FullAccess {
            let data = self.butler_data.clone();
            let root = path.clone();
            let inventory = inventory.clone();
            root_pins = tokio::task::spawn_blocking(move || {
                let mut pins = vec![inventory.pin_root(&root)?, inventory.pin_root(&data)?];
                let artifacts = data.join(butler_platform::data_paths::ARTIFACTS);
                butler_platform::secure_fs::create_private_dir_all(&artifacts)?;
                pins.push(inventory.pin_root(&artifacts)?);
                if sandbox_on {
                    for relative in [
                        butler_platform::data_paths::PROJECT_WRITE_CACHE,
                        butler_platform::data_paths::PROJECT_WRITE_TMP,
                    ] {
                        let path = data.join(relative);
                        butler_platform::secure_fs::create_private_dir_all(&path)?;
                        pins.push(inventory.pin_root(&path)?);
                    }
                }
                Ok::<_, std::io::Error>(pins)
            })
            .await
            .map_err(|_| error("workspace_unavailable"))?
            .map_err(|_| error("workspace_unavailable"))?;
        }
        if sandbox_on {
            let inventory_root = path.clone();
            tokio::task::spawn_blocking(move || {
                butler_platform::command_sandbox::prewarm_project(&inventory_root);
            });
        }
        Ok((path, root_pins, inventory))
    }
}

impl GuidedTurnFactoryAdapter {
    pub(super) fn file_effects(
        &self,
        workspace: &butler_turn::workspace::WorkspaceReference,
        phase: &butler_turn::btcc::GuidedPhaseSelection,
    ) -> crate::host::GuidedFileEffects {
        let policy = &phase.execution_policy;
        let workspace_path = std::path::Path::new(&policy.workspace_path);
        let mutation_scope = policy.worker_mutation_scope();
        crate::host::GuidedFileEffects::new(
            self.capabilities.clone(),
            crate::host::RegisteredWriteContext {
                allowed_folders: Vec::new(),
                workspace_reference: Some(workspace.clone()),
                workspace_path: workspace_path.to_path_buf(),
                butler_data: self.butler_data.clone(),
                protected_ledger_roots: self.protected_ledger_roots.clone(),
                allowed_tools_and_effects: None,
                mutation_scope: mutation_scope.map(<[String]>::to_vec),
                installation_root: Some(self.installation_root.clone()),
                contained: false,
            },
            butler_turn::workspace::EffectFileScope {
                allowed_folders: Vec::new(),
                inventory: workspace.read_inventory(),
                workspace: workspace_path.to_path_buf(),
                butler_data: self.butler_data.clone(),
                protected_roots: self.protected_ledger_roots.clone(),
                installation_root: Some(self.installation_root.clone()),
                contained: false,
            },
        )
    }
}
