use std::collections::HashMap;

use butler_turn::btcc::{ExternalCliProbeStatus, probe_external_cli};
use futures_util::future::join_all;
use serde_json::Value;

pub(super) async fn apply_external_cli_availability(value: &mut Value) {
    let lists = ["registered_models", "models"];
    let mut providers: Vec<String> = lists
        .iter()
        .filter_map(|list| value.get(*list).and_then(Value::as_array))
        .flatten()
        .filter(|model| model["external_cli"].as_bool() == Some(true))
        .filter_map(|model| model["provider_id"].as_str())
        .map(str::to_owned)
        .collect();
    providers.sort_unstable();
    providers.dedup();
    if providers.is_empty() {
        return;
    }
    let statuses: HashMap<String, ExternalCliProbeStatus> = join_all(
        providers
            .into_iter()
            .map(|id| async move { (id.clone(), probe_external_cli(&id).await.status) }),
    )
    .await
    .into_iter()
    .collect();
    for list in lists {
        if let Some(models) = value.get_mut(list).and_then(Value::as_array_mut) {
            for model in models {
                if model["external_cli"].as_bool() == Some(true) {
                    let status = model["provider_id"]
                        .as_str()
                        .and_then(|id| statuses.get(id).copied());
                    model["availability"] = availability_label(status).into();
                }
            }
        }
    }
}

fn availability_label(status: Option<ExternalCliProbeStatus>) -> &'static str {
    match status {
        Some(ExternalCliProbeStatus::Ready) => "ready",
        Some(ExternalCliProbeStatus::SignedOut) => "sign_in_required",
        _ => "not_installed",
    }
}
