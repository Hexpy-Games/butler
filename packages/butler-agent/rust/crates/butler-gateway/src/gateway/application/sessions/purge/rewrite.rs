use butler_platform::{fs_space, sqlite};
use tokio_util::sync::CancellationToken;

use super::{AppApplication, AppStorageError, GatewayApplicationError, app_error, app_rows};

async fn rewrite_app(
    app: &AppApplication,
    stop: &CancellationToken,
) -> Result<bool, GatewayApplicationError> {
    if app
        .storage
        .read(|db| sqlite::is_rewritten(db).map_err(AppStorageError::sqlite))
        .await
        .map_err(app_error)?
    {
        return Ok(true);
    }
    let Some(held) = app.dependencies.conversation_purge.hold_replies() else {
        return Ok(false);
    };
    let stopped = stop.clone();
    let path = app
        .storage
        .exclusive(move |db| {
            sqlite::rewrite(
                db.path().unwrap_or_default(),
                fs_space::available_bytes,
                &stopped,
            )
            .map_err(AppStorageError::sqlite)
        })
        .await
        .map_err(app_error)?;
    // The first write may copy the log itself: no reply runs until that is over.
    let copied = sqlite::copy_back(path, stop)
        .await
        .map_err(GatewayApplicationError::internal_from)?;
    drop(held);
    if copied {
        app_rows::empty_wal(app).await?;
    }
    Ok(true)
}

/// False when a running reply left a rewrite for later.
pub(super) async fn run(app: &AppApplication, stop: &CancellationToken) -> bool {
    match rewrite_app(app, stop).await {
        Ok(false) => return false,
        Ok(true) => {}
        Err(error) => tracing::warn!(?error, "App storage rewrite left for a later deletion"),
    }
    let port = &app.dependencies.conversation_purge;
    match port.rewrite_stores(stop.clone()).await {
        Ok(done) => done,
        Err(error) => {
            tracing::warn!(?error, "Storage rewrite left for a later deletion");
            true
        }
    }
}
