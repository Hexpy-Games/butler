use std::collections::HashMap;

use butler_turn::conversation::AgentConversationStore;
use serde_json::Value;

use super::{AppQuoteSource, GatewayApplicationError, MessageContent};

pub async fn resolve_quotes(
    content: Option<&MessageContent>,
    sources: &HashMap<String, AppQuoteSource>,
    conversations: &AgentConversationStore,
) -> Result<Vec<Value>, GatewayApplicationError> {
    let Some(quotes) = content
        .and_then(|content| content.extra.get("quotes"))
        .and_then(Value::as_array)
    else {
        return Ok(Vec::new());
    };
    let mut resolved = Vec::with_capacity(quotes.len());
    let mut outside_turns = HashMap::new();
    for quote in quotes {
        let Some(mut quote) = quote.as_object().cloned() else {
            continue;
        };
        if quote
            .get("source")
            .and_then(|source| source.get("kind"))
            .and_then(Value::as_str)
            == Some("page")
        {
            quote.insert("from".into(), "page".into());
            quote.insert("outside".into(), true.into());
            quote.remove("sent_at");
            resolved.push(Value::Object(quote));
            continue;
        }
        let source = quote
            .get("source")
            .and_then(|source| source.get("message_id"))
            .and_then(Value::as_str)
            .and_then(|id| sources.get(id));
        quote.insert(
            "from".into(),
            source
                .map_or("unknown", |source| source.role.as_str())
                .into(),
        );
        if let Some(source) = source {
            quote.insert("sent_at".into(), source.created_at.clone().into());
        }
        let outside = if let Some(turn) = source.and_then(|source| source.turn_id.as_deref()) {
            if let Some(outside) = outside_turns.get(turn) {
                *outside
            } else {
                let outside = conversations
                    .turn_outside(turn)
                    .await
                    .map_err(GatewayApplicationError::internal_from)?
                    .unwrap_or(true);
                outside_turns.insert(turn, outside);
                outside
            }
        } else {
            true
        };
        if outside {
            quote.insert("outside".into(), true.into());
        }
        resolved.push(Value::Object(quote));
    }
    Ok(resolved)
}
