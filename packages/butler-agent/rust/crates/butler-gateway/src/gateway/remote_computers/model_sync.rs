use super::model_state::{self, ModelState};
use super::{AppSetupPort, Computer, HttpError, relay, remote_error, store};
use butler_models::models::{
    ComputerKey, ComputerModel, ComputerModels, RegisteredHostedModelConfig,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{path::Path, sync::Arc};
use tokio_util::sync::CancellationToken;

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(in crate::gateway) enum ModelSource {
    #[default]
    None,
    Follow,
    Chatgpt,
    Key(String),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::gateway) struct ModelInput {
    #[serde(default)]
    pub model_source: Option<ModelSource>,
    #[serde(default)]
    pub default_model: Option<String>,
    #[serde(default)]
    pub open_sign_in: bool,
}

pub(in crate::gateway) async fn update(
    setup: &Arc<dyn AppSetupPort>,
    root: &Path,
    path: &str,
    version: &str,
    input: ModelInput,
    cancel: CancellationToken,
) -> Result<Computer, HttpError> {
    let id = path
        .strip_prefix("/computers/")
        .filter(|id| !id.is_empty() && !id.contains('/'))
        .ok_or_else(|| HttpError::public(404, "not_found", "Route not found."))?;
    let source = input.model_source;
    if let Some(ModelSource::Key(id)) = &source {
        setup.computer_model(Some(id.clone())).await?;
    }
    let (_lock, this) = super::locked(root, id).await?;
    let default_model = input.default_model;
    if default_model.as_ref().is_some_and(|desired| {
        !this
            .model
            .models
            .iter()
            .any(|entry| entry.model_ref == *desired)
    }) {
        return Err(HttpError::public(
            400,
            "computer_model_unavailable",
            "This model is not available on this computer.",
        ));
    }
    let apply_default = default_model.is_some();
    let computer = store::update(
        root.join("config/computers.json"),
        id.to_owned(),
        move |c| {
            if let Some(source) = source {
                c.model_source = source;
            }
            if let Some(default_model) = default_model {
                c.model.default_model = Some(default_model);
            }
        },
    )
    .await?;
    if matches!(
        computer.model_source,
        ModelSource::Follow | ModelSource::Key(_)
    ) || apply_default
    {
        let (_, sync) = super::connect(setup, root, version, &computer, cancel).await?;
        sync?;
    }
    super::list(root)
        .await?
        .into_iter()
        .find(|computer| computer.id == id)
        .ok_or_else(|| HttpError::public(404, "computer_not_found", "Computer not found."))
}

async fn plan(
    setup: &Arc<dyn AppSetupPort>,
    source: &ModelSource,
) -> Result<ComputerModels, HttpError> {
    let mut plan = match source {
        ModelSource::Follow => setup.computer_model(None).await?,
        ModelSource::Key(id) => setup.computer_model(Some(id.clone())).await?,
        ModelSource::Chatgpt | ModelSource::None => ComputerModels {
            model: ComputerModel::None,
            keys: Vec::new(),
        },
    };
    if let (
        ModelSource::Key(_),
        ComputerModel::Key {
            credential_id,
            model,
        },
    ) = (source, &mut plan.model)
    {
        plan.keys.retain(|key| key.credential_id == *credential_id);
        // A synthesized routine model is not part of the key's registered models.
        let mut registered = plan.keys.iter().flat_map(|key| &key.models);
        if model.as_ref().is_none_or(|model| {
            !registered
                .clone()
                .any(|entry| entry.model_ref == model.model_ref)
        }) {
            *model = registered.next().cloned().map(Box::new);
        }
    }
    Ok(plan)
}

async fn send_keys(
    setup: &Arc<dyn AppSetupPort>,
    computer: &Computer,
    keys: Vec<ComputerKey>,
    previous: &[String],
    sent: &mut Vec<String>,
    cancel: &CancellationToken,
) -> Result<(), HttpError> {
    for key in keys {
        let saved_key = setup.saved_provider_key(key.credential_id).await?;
        let body =
            json!({"provider_id": saved_key.provider_id, "api_key": saved_key.api_key.expose()});
        let saved = relay::data(
            relay::request(
                computer,
                "POST",
                "/credentials",
                body.to_string().into_bytes(),
                cancel.clone(),
            )
            .await?,
        )?;
        let remote_id = saved["credential"]["id"]
            .as_str()
            .ok_or(HttpError::Internal)?;
        let created = saved["created"].as_bool().ok_or(HttpError::Internal)?;
        if created || previous.iter().any(|id| id == remote_id) {
            sent.push(remote_id.to_owned());
        }
        for model in &key.models {
            register(computer, model, remote_id, cancel.clone()).await?;
        }
    }
    Ok(())
}

async fn register(
    computer: &Computer,
    model: &RegisteredHostedModelConfig,
    remote_id: &str,
    cancel: CancellationToken,
) -> Result<(), HttpError> {
    let body = json!({
        "provider_id": model.provider_id, "model_id": model.model_id,
        "auth_type": "api_key", "credential_id": remote_id,
    });
    relay::data(
        relay::request(
            computer,
            "POST",
            "/model-catalog/registered-models",
            body.to_string().into_bytes(),
            cancel,
        )
        .await?,
    )?;
    Ok(())
}

async fn remove_stale(
    computer: &Computer,
    previous: Vec<String>,
    sent: &mut Vec<String>,
    cancel: &CancellationToken,
) {
    for id in previous {
        if !sent.contains(&id)
            && !relay::request(
                computer,
                "DELETE",
                &format!("/credentials/{id}?force=true"),
                Vec::new(),
                cancel.clone(),
            )
            .await
            .is_ok_and(|reply| matches!(reply.status, 200 | 404))
        {
            sent.push(id);
        }
    }
}

pub(super) async fn sync(
    setup: &Arc<dyn AppSetupPort>,
    root: &Path,
    computer: &Computer,
    cancel: CancellationToken,
) -> Result<(), HttpError> {
    let mut previous = computer.model.sent_credentials.clone();
    if let Some(id) = &computer.sent_credential
        && !previous.contains(id)
    {
        previous.push(id.clone());
    }
    let source = &computer.model_source;
    let sync_keys = matches!(source, ModelSource::Follow | ModelSource::Key(_));
    let plan = plan(setup, source).await;
    let mut sent = Vec::new();
    let mut failed = plan.is_err();
    let mut desired = computer.model.default_model.clone();
    let mut wants_chatgpt = *source == ModelSource::Chatgpt;
    if let Ok(plan) = plan {
        wants_chatgpt |=
            *source == ModelSource::Follow && matches!(plan.model, ComputerModel::ChatGpt);
        if desired.is_none()
            && let ComputerModel::Key {
                model: Some(model), ..
            } = &plan.model
        {
            desired = Some(model.model_ref.clone());
        }
        failed = send_keys(setup, computer, plan.keys, &previous, &mut sent, &cancel)
            .await
            .is_err();
    }
    if sync_keys && !failed {
        remove_stale(computer, previous, &mut sent, &cancel).await;
    } else {
        previous.retain(|id| !sent.contains(id));
        sent.extend(previous);
    }
    let available = model_state::available(computer, &sent, cancel.clone()).await;
    let mut model = computer.model.clone();
    model.sent_credentials = sent;
    if let Ok((models, signed_in, remote_default)) = available {
        let mut applied = false;
        if let Some(desired) = &desired
            && models.iter().any(|entry| entry.model_ref == *desired)
        {
            applied = model_state::apply(computer, desired, cancel).await.is_ok();
            failed |= !applied;
        }
        model.model_state = model_state::state(
            desired.as_deref(),
            applied,
            &models,
            signed_in,
            &remote_default,
            wants_chatgpt,
        );
        model.applied_model = desired.filter(|_| applied);
        model.models = models;
        model.chatgpt_signed_in = signed_in;
    } else {
        failed = true;
    }
    let path = root.join("config/computers.json");
    store::update(path, computer.id.clone(), move |c| {
        c.sent_credential = None;
        c.ai_connected = model.model_state == ModelState::Ready;
        c.model = model;
    })
    .await?;
    if failed {
        return Err(remote_error(
            "remote_model_sync_failed",
            "Could not send the model to this computer.",
        ));
    }
    Ok(())
}
