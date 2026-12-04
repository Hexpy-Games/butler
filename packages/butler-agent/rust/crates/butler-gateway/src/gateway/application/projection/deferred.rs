//! Replays terminal events staged while their terminal records were not yet
//! decidable: accept projects the final result, reject retires the staging row.

use super::{ProjectionContext, owner::diagnostics, project_final, staging, terminal_records};
use crate::gateway::application::{GatewayApplicationError, app_error};

pub(super) async fn sync_deferred_once(
    context: &ProjectionContext,
) -> Result<bool, GatewayApplicationError> {
    let mut after = String::new();
    loop {
        let before = after.clone();
        match sync_deferred_step(context, &mut after).await {
            Ok(true) => {}
            Ok(false) => break,
            Err(error) if before != after => {
                eprintln!(
                    "[gateway] transcript projection failed: {}",
                    diagnostics::code(&error)
                );
            }
            Err(error) => return Err(error),
        }
    }
    Ok(false)
}

pub(super) async fn sync_deferred_step(
    context: &ProjectionContext,
    after: &mut String,
) -> Result<bool, GatewayApplicationError> {
    let cursor = after.clone();
    let row = context
        .storage
        .read(move |db| staging::deferred_batch(db, &cursor, 1))
        .await
        .map_err(app_error)?
        .into_iter()
        .next();
    let Some((action, chat, event)) = row else {
        return Ok(false);
    };
    *after = action.clone();
    let root = context.butler_data.clone();
    let check = event.clone();
    let disposition =
        tokio::task::spawn_blocking(move || terminal_records::disposition(&root, &check))
            .await
            .map_err(GatewayApplicationError::internal_from)?;
    match disposition {
        terminal_records::Disposition::Defer => {}
        terminal_records::Disposition::Accept => {
            let _ = project_final(context, chat, event, None).await?;
        }
        terminal_records::Disposition::Reject => {
            context
                .storage
                .execute(move |db| staging::delete(db, &action))
                .await
                .map_err(app_error)?;
        }
    }
    Ok(true)
}
