//! What the runtime still holds that moves work forward, and the child pass of
//! Settings › 대화 오류 수정.
use super::*;
use butler_gateway::gateway::{AppChildRepair, AppLiveWork};
use std::collections::HashSet;

/// Requests first, then queue records: work moves from a request to a queued
/// record, so reading in that order cannot miss it between the two reads.
pub(super) async fn live_work(
    adapter: &AppSubsessions,
    candidate_turns: Vec<String>,
) -> Result<AppLiveWork, GatewayApplicationError> {
    let sources = adapter
        .authority
        .live_sources()
        .await
        .map_err(GatewayApplicationError::internal_from)?;
    let routes = adapter
        .inbound
        .live_routes_async(candidate_turns.into_iter().collect())
        .await
        .map_err(GatewayApplicationError::internal_from)?;
    let mut live = AppLiveWork {
        turns: routes.turns,
        sessions: routes.sessions,
        settled_turns: routes.settled_turns,
    };
    for (session, turn) in sources {
        live.sessions.insert(session);
        live.turns.insert(turn);
    }
    Ok(live)
}

/// Relations first, then the live read, then the close.
pub(super) async fn repair_children(
    adapter: &AppSubsessions,
    open_sessions: HashSet<String>,
    candidate_turns: Vec<String>,
) -> Result<AppChildRepair, GatewayApplicationError> {
    let read = adapter
        .service
        .child_repair_candidates()
        .await
        .map_err(GatewayApplicationError::internal_from)?;
    let live = live_work(adapter, candidate_turns).await?;
    let child_live = butler_turn::btcc::ChildLiveWork {
        turns: live.turns.clone(),
        sessions: live.sessions.clone(),
    };
    let repair = adapter
        .service
        .repair_children(read, &child_live, &open_sessions)
        .await
        .map_err(GatewayApplicationError::internal_from)?;
    Ok(AppChildRepair {
        failed: repair.failed,
        cancelled: repair.cancelled,
        live,
    })
}
