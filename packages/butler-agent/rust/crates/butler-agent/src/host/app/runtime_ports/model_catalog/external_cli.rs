use butler_turn::btcc::{
    ExternalCliProbeStatus, agy_models, external_cli_min_version, probe_external_cli,
    refresh_agy_models,
};
use serde_json::Value;

pub(super) async fn statuses() -> [(&'static str, ExternalCliProbeStatus); 2] {
    let (claude, agy) = tokio::join!(
        probe_external_cli("claude-subscription"),
        probe_external_cli("agy"),
    );
    if agy.status == ExternalCliProbeStatus::Ready && agy_models().is_none() {
        refresh_agy_models().await;
    }
    [("claude-subscription", claude.status), ("agy", agy.status)]
}

pub(super) fn apply_external_cli_availability(
    value: &mut Value,
    statuses: &[(&str, ExternalCliProbeStatus)],
) {
    for list in ["registered_models", "models"] {
        if let Some(models) = value.get_mut(list).and_then(Value::as_array_mut) {
            for model in models {
                if model["external_cli"].as_bool() == Some(true) {
                    let provider_id = model["provider_id"].as_str();
                    let status = provider_id.and_then(|id| {
                        statuses
                            .iter()
                            .find(|(provider, _)| *provider == id)
                            .map(|(_, status)| *status)
                    });
                    let min_version = provider_id.and_then(external_cli_min_version);
                    model["availability"] = availability_label(status).into();
                    if status == Some(ExternalCliProbeStatus::UpdateRequired) {
                        model["min_version"] = min_version.into();
                    }
                }
            }
        }
    }
}

fn availability_label(status: Option<ExternalCliProbeStatus>) -> &'static str {
    match status {
        Some(ExternalCliProbeStatus::Ready) => "ready",
        Some(ExternalCliProbeStatus::SignedOut) => "sign_in_required",
        Some(ExternalCliProbeStatus::UpdateRequired) => "update_required",
        Some(ExternalCliProbeStatus::NotInstalled) => "not_installed",
        Some(ExternalCliProbeStatus::Unknown) | None => "unknown",
    }
}
