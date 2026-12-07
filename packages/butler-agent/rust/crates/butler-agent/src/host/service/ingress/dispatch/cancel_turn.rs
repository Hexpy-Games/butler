//! A `cancel_turn` control record: the Stop reaches BTCC by turn id first.

use butler_turn::btcc::{Btcc, StopRequest, TurnOutcome};
use butler_turn::workspace::{SessionBindingStore, StoredSessionBinding};

use super::super::{
    IngressError,
    bind::{self, Envelope},
};
use super::errors;

/// Stops the turn, then returns the binding its outcome is reported on, or
/// `None` while its session is unbound.
pub(super) async fn run(
    envelope: &Envelope,
    btcc: &Btcc,
    bindings: &SessionBindingStore,
) -> Result<Option<(StoredSessionBinding, TurnOutcome)>, IngressError> {
    let turn_id = bind::routed_turn_id(envelope);
    if envelope
        .control
        .as_ref()
        .and_then(|value| value.get("turnId"))
        .and_then(serde_json::Value::as_str)
        != Some(turn_id)
    {
        return Err(IngressError::new(
            "inbound_control_invalid",
            "Cancellation identity mismatch",
        ));
    }
    // BTCC accepts a Stop before admission; the binding only routes the report.
    let outcome = btcc
        .stop_turn(StopRequest {
            turn_id: turn_id.into(),
        })
        .await
        .map_err(|error| errors::stop_persistence_error(&error))?;
    match bind::existing_control_binding(envelope, bindings).await {
        Ok(binding) => Ok(Some((binding, outcome))),
        // Unbound means unadmitted: the turn's run record reports the cancellation.
        Err(error) if error.code == "session_binding_missing" => Ok(None),
        Err(error) => Err(error),
    }
}
