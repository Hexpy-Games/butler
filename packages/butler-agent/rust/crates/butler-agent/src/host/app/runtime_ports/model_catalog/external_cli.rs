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
    let ready = tokio::task::spawn_blocking(move || {
        providers
            .into_iter()
            .filter(|id| {
                butler_turn::btcc::cli_binary(id)
                    .and_then(|bin| butler_platform::launcher::find_executable(&bin))
                    .is_some()
            })
            .collect::<Vec<_>>()
    })
    .await
    .unwrap_or_default();
    for list in lists {
        if let Some(models) = value.get_mut(list).and_then(Value::as_array_mut) {
            for model in models {
                if model["external_cli"].as_bool() == Some(true) {
                    let ok = model["provider_id"]
                        .as_str()
                        .is_some_and(|id| ready.iter().any(|found| found == id));
                    model["availability"] = if ok { "ready" } else { "not_installed" }.into();
                }
            }
        }
    }
}
