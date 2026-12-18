use butler_gateway::gateway::GatewayApplicationError;
use butler_models::mcp_client::McpClient;
use butler_models::models::{
    ModelConfiguration, ModelProviderMetadata, ProviderVisualCapabilityFuture,
    ProviderVisualCapabilityPort, VisualAttachmentManifest, image_admission_for_catalog_entry,
};
use butler_turn::btcc::{AttachmentKind, TurnMessage};
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

pub(crate) struct ZaiVisionCapability {
    mcp: Arc<McpClient>,
}

impl ZaiVisionCapability {
    pub(crate) fn new(mcp: Arc<McpClient>) -> Self {
        Self { mcp }
    }
}

impl ProviderVisualCapabilityPort for ZaiVisionCapability {
    fn zai_vision_tool_capability_digest<'a>(
        &'a self,
        metadata: &'a ModelProviderMetadata,
        cancellation: &'a CancellationToken,
    ) -> ProviderVisualCapabilityFuture<'a> {
        Box::pin(async move {
            Box::pin(self.mcp.zai_vision_tool_capability_digest(
                &metadata.provider_id,
                &metadata.model_id,
                metadata.credential_id.as_deref(),
                cancellation,
            ))
            .await
            .map_err(|_| ())
        })
    }
}

/// Returns current public model facts and freezes the live Z.AI image carrier
/// digest into the existing admitted catalog entry. No provider request or
/// model credential resolution is performed here.
///
/// The models are the ones the App lets the user select: the registered
/// models when any are registered, otherwise the whole catalog (a
/// subscription-only setup registers none).
pub(crate) async fn catalog_for_visual_admission(
    models: &ModelConfiguration,
    mcp: &McpClient,
    model_ref: &str,
) -> Result<Vec<ModelProviderMetadata>, GatewayApplicationError> {
    let read = models
        .read()
        .await
        .map_err(GatewayApplicationError::internal_from)?;
    let view = read.catalog.view();
    let mut catalog = if view.registered_models.is_empty() {
        view.models.clone()
    } else {
        view.registered_models.clone()
    };
    let Some(entry) = catalog
        .iter_mut()
        .find(|entry| entry.model_ref == model_ref)
    else {
        return Ok(catalog);
    };
    if entry.provider_id != "zai"
        || entry.model_id != butler_models::models::ZAI_IMAGE_MODEL
        || entry.image_carrier_protocol.as_deref() != Some("zai_mcp_vision")
    {
        return Ok(catalog);
    }
    let digest = Box::pin(mcp.zai_vision_tool_capability_digest(
        &entry.provider_id,
        &entry.model_id,
        entry.credential_id.as_deref(),
        &CancellationToken::new(),
    ))
    .await
    .map_err(|source| carrier_unavailable().with_source(source))?;
    entry.image_input_support = Some("supported".into());
    entry.image_capability_source = Some("provider_discovery".into());
    entry.image_route_health = Some("healthy".into());
    entry.image_capability_digest = Some(digest.clone());
    entry.image_tool_capability_digest = Some(digest);
    entry.image_tool_server_id = Some("zai-vision".into());
    entry.image_tool_name = Some("analyze_image".into());
    Ok(catalog)
}

/// A child turn sees its parent's images through its own model's admission.
pub(crate) async fn admit_child_images(
    models: &ModelConfiguration,
    mcp: &McpClient,
    model_ref: &str,
    message: &mut TurnMessage,
) -> Result<(), GatewayApplicationError> {
    let manifests = message
        .attachments
        .iter()
        .filter(|attachment| attachment.kind == AttachmentKind::Image)
        .filter_map(|attachment| attachment.visual_manifest.clone())
        .map(serde_json::from_value::<VisualAttachmentManifest>)
        .collect::<Result<Vec<_>, _>>()
        .map_err(GatewayApplicationError::internal_from)?;
    if manifests.is_empty() {
        return Ok(());
    }
    // No user waits on a child turn: a model that cannot take images now gets none.
    let admitted = Box::pin(catalog_for_visual_admission(models, mcp, model_ref))
        .await
        .ok()
        .and_then(|catalog| {
            let entry = catalog.iter().find(|entry| entry.model_ref == model_ref);
            image_admission_for_catalog_entry(entry, &manifests).ok()
        });
    match admitted {
        Some(admitted) => {
            message.image_admission = Some(
                serde_json::to_value(admitted).map_err(GatewayApplicationError::internal_from)?,
            );
        }
        None => {
            for attachment in &mut message.attachments {
                if attachment.kind == AttachmentKind::Image {
                    attachment.visual_manifest = None;
                }
            }
        }
    }
    Ok(())
}

fn carrier_unavailable() -> GatewayApplicationError {
    GatewayApplicationError::Public {
        status: 409,
        code: "image_carrier_unavailable".into(),
        message: "The Z.AI image carrier could not be verified.".into(),
        source: None,
    }
}
