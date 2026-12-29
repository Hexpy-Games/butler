use std::{
    io::Write,
    path::PathBuf,
    sync::Arc,
    time::{Duration, SystemTime},
};

use butler_models::models::{ModelCatalog, ModelConfiguration};
use butler_runtime::operations::ModelCatalogSource;
use tokio_util::sync::CancellationToken;

pub(super) fn start(
    configuration: Arc<ModelConfiguration>,
    data_root: PathBuf,
    stop: CancellationToken,
) {
    tokio::spawn(async move {
        let source = match ModelCatalogSource::from_environment() {
            Ok(Some(source)) => source,
            Ok(None) => return,
            Err(error) => {
                tracing::debug!(%error, "Model catalog refresh failed");
                return;
            }
        };
        let mut last_success = None;
        loop {
            if last_success.is_none_or(|last: SystemTime| {
                last.elapsed()
                    .map_or(true, |elapsed| elapsed >= Duration::from_hours(24))
            }) {
                match attempt(&source, &stop, configuration.clone(), data_root.clone()).await {
                    Ok(()) => last_success = Some(SystemTime::now()),
                    Err(error) => tracing::debug!(%error, "Model catalog refresh failed"),
                }
            }
            tokio::select! {
                () = stop.cancelled() => break,
                () = tokio::time::sleep(Duration::from_hours(1)) => {}
            }
        }
    });
}

async fn attempt(
    source: &ModelCatalogSource,
    stop: &CancellationToken,
    configuration: Arc<ModelConfiguration>,
    data_root: PathBuf,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let bytes = source.fetch(stop).await?;
    tokio::task::spawn_blocking(move || {
        configuration.replace_catalog(&bytes, |bytes| {
            std::fs::create_dir_all(data_root.join("cache"))?;
            butler_platform::secure_fs::replace_private(
                &data_root.join(ModelCatalog::CACHE_FILE),
                |file| file.write_all(bytes),
                std::convert::identity,
            )
        })?;
        Ok(())
    })
    .await?
}
