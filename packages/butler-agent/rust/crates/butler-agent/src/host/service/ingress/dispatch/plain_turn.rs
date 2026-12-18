//! A plain inbound turn, run on its bound session.

use std::path::Path;

use butler_models::{mcp_client::McpClient, models::ModelConfiguration};
use butler_turn::btcc::{Btcc, SubsessionService, TurnOutcome};
use butler_turn::workspace::{SessionBindingStore, StoredSessionBinding};
use tokio_util::sync::CancellationToken;

use super::super::{
    IngressError,
    bind::{self, Envelope},
};
use super::errors;
use crate::host::guided::vision::admit_child_images;

/// Runs the turn, or returns `None` for a child turn with nothing left to
/// continue, which settles without a Turn.
pub(super) async fn run(
    envelope: &Envelope,
    (btcc, shutdown): (&Btcc, &CancellationToken),
    bindings: &SessionBindingStore,
    data_root: &Path,
    subsessions: &SubsessionService,
    visual: (&ModelConfiguration, &McpClient),
) -> Result<Option<(StoredSessionBinding, TurnOutcome)>, IngressError> {
    if !admissible(envelope, subsessions).await? {
        return Ok(None);
    }
    #[cfg(feature = "e2e-fixtures")]
    butler_turn::btcc::pause_for_test("session_bind", bind::routed_turn_id(envelope)).await;
    let mut request = bind::bind_and_request(envelope, bindings, data_root).await?;
    if let Some(context) = &envelope.native_steward_context {
        let model_ref = context["modelRef"].as_str().ok_or_else(|| {
            IngressError::new(
                "child_image_admission_failed",
                "Missing child model reference",
            )
        })?;
        Box::pin(admit_child_images(
            visual.0,
            visual.1,
            model_ref,
            &mut request.message,
        ))
        .await
        .map_err(|source| {
            IngressError::new(
                "child_image_admission_failed",
                "Child image admission failed",
            )
            .with_source(source)
        })?;
    }
    let session_id = request.session_id.clone();
    let outcome = super::super::shutdown::run(btcc, request, shutdown)
        .await
        .map_err(|error| errors::turn_error(&error))?;
    let binding = bindings
        .get_by_session_id(&session_id)
        .await
        .map_err(|source| {
            IngressError::new("session_binding_unavailable", "Session binding unavailable")
                .with_source(source)
        })?
        .ok_or_else(|| {
            IngressError::new("session_binding_missing", "Session binding unavailable")
        })?;
    Ok(Some((binding, outcome)))
}

async fn admissible(
    envelope: &Envelope,
    subsessions: &SubsessionService,
) -> Result<bool, IngressError> {
    let Some(session) = envelope
        .native_steward_context
        .as_ref()
        .and(envelope.routing_hints.as_ref())
        .and_then(|hints| hints.session_id.as_deref())
    else {
        return Ok(true);
    };
    subsessions
        .child_turn_admissible(session, bind::routed_turn_id(envelope))
        .await
        .map_err(|error| IngressError::new("subsession_admission_unavailable", error.code()))
}
