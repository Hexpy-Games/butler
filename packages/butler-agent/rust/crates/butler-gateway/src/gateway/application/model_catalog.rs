//! Typed operations for the existing Models owner exposed by the App API.

use butler_models::models::ModelProviderMetadata;
use serde_json::Value;
use tokio_util::sync::CancellationToken;

use crate::gateway::ApplicationFuture;

#[path = "model_edits.rs"]
mod model_edits;

pub enum AppModelCatalogCommand {
    Read,
    ReadImageModel,
    SetImageModel(Value),
    AddCustomImageModel(Value),
    RegisterImageModel(Value),
    UnregisterImageModel(String),
    UpsertCredential(Value),
    RegisterHosted(Value),
    UpdateHosted { lookup: String, input: Value },
    DeleteHosted(String),
    DiscoverLocal(Value),
    RegisterLocal(Value),
    UpdateLocal { lookup: String, input: Value },
    DeleteLocal(String),
}

pub enum AppVoiceCommand {
    Read,
    Select(Value),
    Register(Value),
    Unregister(String),
    AddCustom(Value),
    StartDownload(String),
    DeleteDownload(String),
    Transcribe(Vec<u8>),
}

pub trait AppVoicePort: Send + Sync + 'static {
    fn voice(&self, command: AppVoiceCommand) -> ApplicationFuture<Value>;
}

pub trait AppModelCatalogPort: Send + Sync + 'static {
    fn image_output_models(&self) -> Vec<ModelProviderMetadata>;
    fn revision(&self) -> tokio::sync::watch::Receiver<u64>;

    fn execute(
        &self,
        command: AppModelCatalogCommand,
        cancellation: CancellationToken,
    ) -> ApplicationFuture<Value>;
}
