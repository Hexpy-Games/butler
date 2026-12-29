//! Typed operations for the existing Models owner exposed by the App API.

use butler_models::models::ModelProviderMetadata;
use serde_json::Value;
use tokio_util::sync::CancellationToken;

use crate::gateway::ApplicationFuture;

pub enum AppModelCatalogCommand {
    Read,
    ReadImageModel,
    SetImageModel(Value),
    AddCustomImageModel(Value),
    RegisterImageModel(Value),
    UnregisterImageModel(String),
    UpsertCredential(Value),
    RegisterHosted(Value),
    DeleteHosted(String),
    DiscoverLocal(Value),
    RegisterLocal(Value),
    UpdateLocal { lookup: String, input: Value },
    DeleteLocal(String),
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
