use serde_json::Value;

use butler_turn::btcc::ProviderRequestError;

pub(super) fn redact_local_error(error: &mut ProviderRequestError, secret: &str) {
    if secret.is_empty() {
        return;
    }
    error.message = redact_text(&error.message, secret);
    error.provider = redact_text(&error.provider, secret);
    error.api = redact_text(&error.api, secret);
    error.endpoint = error
        .endpoint
        .take()
        .map(|value| redact_text(&value, secret));
    error.model = error.model.take().map(|value| redact_text(&value, secret));
    error.cause = error.cause.take().map(|value| redact_text(&value, secret));
    error.timeout_kind = error
        .timeout_kind
        .take()
        .map(|value| redact_text(&value, secret));
    error.retry_at = error
        .retry_at
        .take()
        .map(|value| redact_text(&value, secret));
    error.provider_request_id = error
        .provider_request_id
        .take()
        .map(|value| redact_text(&value, secret));
    error.provider_error_code = error
        .provider_error_code
        .take()
        .map(|value| redact_text(&value, secret));
    error.provider_error_type = error
        .provider_error_type
        .take()
        .map(|value| redact_text(&value, secret));
    error.rate_limit = error
        .rate_limit
        .take()
        .map(|value| Box::new(redact_value(*value, secret)));
    error.provider_error_details = error
        .provider_error_details
        .take()
        .map(|value| Box::new(redact_value(*value, secret)));
}

fn redact_text(value: &str, secret: &str) -> String {
    value.replace(secret, "[REDACTED]")
}

fn redact_value(value: Value, secret: &str) -> Value {
    match value {
        Value::String(value) => Value::String(redact_text(&value, secret)),
        Value::Array(values) => Value::Array(
            values
                .into_iter()
                .map(|value| redact_value(value, secret))
                .collect(),
        ),
        Value::Object(values) => Value::Object(
            values
                .into_iter()
                .map(|(key, value)| (redact_text(&key, secret), redact_value(value, secret)))
                .collect(),
        ),
        value => value,
    }
}
