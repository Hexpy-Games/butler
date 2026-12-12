//! Settings hides allows that a saved "always ask" makes unused.
use butler_gateway::gateway::{AppGrantView, GatewayApplicationError};
use butler_turn::btcc::{PermissionRuleRow, hidden_by_ask};

/// The listed grants without the allows a winning ask governs. Paths are
/// resolved on a blocking worker, and only when an ask is saved.
pub(super) async fn without_asked(
    mut grants: Vec<AppGrantView>,
    rules: Vec<PermissionRuleRow>,
) -> Result<Vec<AppGrantView>, GatewayApplicationError> {
    if !rules.iter().any(|row| row.effect == "ask") {
        return Ok(grants);
    }
    tokio::task::spawn_blocking(move || {
        grants.retain(|g| {
            g.effect != "allow"
                || !hidden_by_ask(
                    &rules,
                    &g.session_id,
                    &g.capability,
                    (&g.workspace_path, g.cwd.as_deref().unwrap_or(&g.target)),
                    !g.grant_ref.starts_with("rule-"),
                )
        });
        grants
    })
    .await
    .map_err(GatewayApplicationError::internal_from)
}
