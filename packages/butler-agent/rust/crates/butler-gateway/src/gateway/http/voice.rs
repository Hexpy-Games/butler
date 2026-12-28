use super::*;
use crate::gateway::AppVoiceCommand;

pub(super) async fn route(
    state: Arc<HttpState>,
    request: Request<Body>,
) -> Result<Response, HttpError> {
    let method = request.method().clone();
    let uri = request.uri().clone();
    let path = uri.path();
    let command = match (&method, path) {
        (&Method::GET, "/settings/voice") => AppVoiceCommand::Read,
        (&Method::PUT, "/settings/voice") => AppVoiceCommand::Select(input(request).await?),
        (&Method::POST, "/settings/voice/registered") => {
            AppVoiceCommand::Register(input(request).await?)
        }
        (&Method::POST, "/settings/voice/custom") => {
            AppVoiceCommand::AddCustom(input(request).await?)
        }
        (&Method::DELETE, path) if path.starts_with("/settings/voice/registered/") => {
            AppVoiceCommand::Unregister(subsessions::decode_component(
                path.trim_start_matches("/settings/voice/registered/"),
            )?)
        }
        (&Method::POST | &Method::DELETE, path)
            if path.starts_with("/settings/voice/downloads/") =>
        {
            let model = subsessions::decode_component(
                path.trim_start_matches("/settings/voice/downloads/"),
            )?;
            if method == Method::POST {
                AppVoiceCommand::StartDownload(model)
            } else {
                AppVoiceCommand::DeleteDownload(model)
            }
        }
        (&Method::POST, "/voice/transcriptions") => {
            let model_ref = params::query(&uri)
                .remove("model")
                .ok_or_else(|| HttpError::public(400, "invalid_request", "Invalid request."))?;
            let bytes = read_body_with_limit(request.into_body(), 10 * 1024 * 1024)
                .await
                .map_err(|error| {
                    let status = if matches!(error, HttpError::PayloadTooLarge) {
                        413
                    } else {
                        400
                    };
                    HttpError::public(status, "voice_audio_invalid", "Invalid WAV.")
                })?;
            AppVoiceCommand::Transcribe {
                model_ref,
                audio: bytes.to_vec(),
            }
        }
        _ => {
            return Err(HttpError::public(
                405,
                "method_not_allowed",
                "Method not allowed.",
            ));
        }
    };
    let data = tokio::select! {
        () = state.shutdown.cancelled() => return Err(HttpError::Internal),
        result = state.application.voice(command) => result?,
    };
    json(
        StatusCode::OK,
        ApiEnvelope {
            protocol_version: APP_PROTOCOL_VERSION,
            data,
        },
    )
}

async fn input(request: Request<Body>) -> Result<Value, HttpError> {
    let bytes = read_body_with_limit(request.into_body(), 64 * 1024).await?;
    serde_json::from_slice(&bytes).map_err(|_| HttpError::invalid_json())
}
