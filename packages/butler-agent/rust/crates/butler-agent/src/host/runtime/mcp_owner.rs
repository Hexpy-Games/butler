use std::{collections::HashMap, path::PathBuf, sync::Arc};

use butler_core::configuration::ConfigurationWrites;
use butler_models::mcp_client::{McpClient, RegistryPathGuard};

pub(super) fn for_runtime(
    paths: &super::RuntimePaths,
    host_environment: &Arc<HashMap<String, String>>,
    registry_writes: Arc<ConfigurationWrites>,
    plugins: Arc<crate::host::plugins::Plugins>,
) -> Arc<McpClient> {
    let client = new(
        paths.data_root.clone(),
        paths.installation_root.clone(),
        host_environment,
        registry_writes,
    );
    Arc::new((*client).clone().with_overlay(plugins))
}

pub(super) fn new(
    data_root: PathBuf,
    installation_root: PathBuf,
    host_environment: &Arc<HashMap<String, String>>,
    registry_writes: Arc<ConfigurationWrites>,
) -> Arc<McpClient> {
    let path_guard: Arc<RegistryPathGuard> = Arc::new(move |data_root, target| {
        let data_real =
            super::super::installation::realpath_or_nearest(data_root).map_err(|source| {
                crate::host::HostError::new("MCP registry DATA path is unavailable.")
                    .with_source(source)
            })?;
        let target_real =
            super::super::installation::realpath_or_nearest(target).map_err(|source| {
                crate::host::HostError::new("MCP registry path is unavailable.").with_source(source)
            })?;
        if !target_real.starts_with(&data_real) {
            return Err("MCP registry path escapes DATA.".into());
        }
        if data_real.starts_with(&installation_root)
            || installation_root.starts_with(&data_real)
            || target_real.starts_with(&installation_root)
        {
            return Err("MCP registry path overlaps the installation.".into());
        }
        Ok(())
    });
    Arc::new(McpClient::with_registry_writer(
        data_root,
        (**host_environment).clone(),
        registry_writes,
        path_guard,
    ))
}

pub(super) async fn open(
    paths: &super::RuntimePaths,
    env: &Arc<HashMap<String, String>>,
    writes: &Arc<ConfigurationWrites>,
    startup: &mut super::startup_trace::Trace,
) -> Result<(Arc<crate::host::plugins::Plugins>, Arc<McpClient>), butler_turn::btcc::BtccError> {
    let plugins = crate::host::plugins::Plugins::open(
        paths.data_root.clone(),
        std::env::args_os().any(|s| s == "--safe-mode"),
        writes.clone(),
        paths.resource_root.join("plugins"),
    )
    .await
    .map_err(super::boundary::setup)?;
    startup.phase("plugins_registry");
    super::vault_switch::open_at_start(&paths.data_root, plugins.clone()).await;
    startup.phase("vault_open");
    let mcp = for_runtime(paths, env, writes.clone(), plugins.clone());
    match mcp.move_typed_secrets().await {
        Ok(n) if n > 0 => butler_core::diagnostic!("[mcp] moved {n} secrets out of the registry"),
        Err(e) => butler_core::diagnostic!("[mcp] secret move failed: {e}"),
        _ => {}
    }
    startup.phase("mcp_secrets");
    Ok((plugins, mcp))
}
pub(super) fn authority(
    plugins: &crate::host::plugins::Plugins,
    stores: &super::RuntimeStores,
    collation: &Arc<butler_core::locale::LocaleCollation>,
    now: Arc<dyn Fn() -> String + Send + Sync>,
) -> Arc<butler_turn::btcc::PrincipalAuthority> {
    let authority = Arc::new(butler_turn::btcc::PrincipalAuthority::new(
        stores.btcc.clone(),
        collation.clone(),
        now,
        Arc::new(|| uuid::Uuid::new_v4().to_string()),
    ));
    plugins.set_authority(authority.clone());
    authority
}
