use butler_log::http::Client;
use serde_json::Value;

use super::{
    ModelConfiguration,
    discovery::{context_from_model, context_from_props, image::fetch_object, positive},
    read_object,
};

async fn stated_size(
    client: &Client,
    api_base_url: &str,
    model_id: &str,
    key: Option<&str>,
) -> (Option<f64>, bool) {
    let root = api_base_url.strip_suffix("/v1").unwrap_or(api_base_url);
    let encoded: String = url::form_urlencoded::byte_serialize(model_id.as_bytes()).collect();
    let models_url = format!("{api_base_url}/models");
    let props_url = format!("{root}/props?model={encoded}");
    let ps_url = format!("{root}/api/ps");
    let native_models_url = format!("{root}/api/v1/models");
    let (models, props, ps, native_models) = tokio::join!(
        fetch_object(client, &models_url, key),
        fetch_object(client, &props_url, key),
        fetch_object(client, &ps_url, key),
        fetch_object(client, &native_models_url, key),
    );
    let replies = [models, props, ps, native_models];
    let all_replied = replies.iter().all(Result::is_ok);
    let [models, props, ps, native_models] = replies.map(|reply| reply.ok().flatten());
    let entry = model_entry(models.as_ref(), model_id);
    let size = props
        .as_ref()
        .and_then(context_from_props)
        .or_else(|| entry.and_then(context_from_model))
        .or_else(|| positive(model_entry(ps.as_ref(), model_id)?.get("context_length")))
        .or_else(|| {
            model_entry(native_models.as_ref(), model_id)?
                .get("loaded_instances")?
                .as_array()?
                .iter()
                .filter_map(|instance| positive(instance.pointer("/config/context_length")))
                .min_by(f64::total_cmp)
        });
    (size, entry.is_some() && all_replied)
}

fn model_entry<'a>(reply: Option<&'a Value>, model_id: &str) -> Option<&'a Value> {
    let reply = reply?;
    reply
        .get("data")
        .and_then(Value::as_array)
        .or_else(|| reply.get("models").and_then(Value::as_array))?
        .iter()
        .find(|entry| {
            ["id", "model", "name", "key"]
                .iter()
                .any(|field| entry.get(field).and_then(Value::as_str) == Some(model_id))
        })
}

impl ModelConfiguration {
    pub(super) async fn learn_loaded_context(&self, model_ref: &str, needed: f64) -> bool {
        let config = read_object(&self.data_root.join("butler.config.json")).await;
        let Some(model) = self
            .local_models(&config)
            .into_iter()
            .find(|model| model.model_ref == model_ref)
        else {
            return true;
        };
        let pair = (model.api_base_url.clone(), model.model_id.clone());
        if model.context_window_tokens.is_some() || self.unstated_sizes.lock().contains(&pair) {
            return true;
        }
        let credentials = match super::local_credentials::read(&self.data_root).await {
            Ok(credentials) => credentials,
            Err(error) => {
                tracing::debug!(%error, "Local model credential read failed");
                return true;
            }
        };
        let (size, listed_and_all_replied) = stated_size(
            &self.client,
            &model.api_base_url,
            &model.model_id,
            credentials.get(&model.model_ref).map(String::as_str),
        )
        .await;
        let Some(size) = size else {
            if listed_and_all_replied {
                self.unstated_sizes.lock().insert(pair);
            }
            return true;
        };
        if size < needed {
            return false;
        }
        if let Err(error) = self
            .store_local_fact(model, "context_window_tokens", Value::from(size))
            .await
        {
            tracing::debug!(%error, "Local model context size write failed");
        }
        true
    }
}
