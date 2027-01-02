//! Renders one conversation turn as text.
use crate::context::{ContextCode, ContextError, ContextResult};

pub(super) fn render_turn(
    turn: &crate::context::ConversationSemanticTurnAtom,
    completed: Option<&str>,
    imported: bool,
) -> ContextResult<String> {
    let mut lines = vec![turn_header(turn, completed, imported)];
    if let Some(outcome) = &turn.outcome {
        lines.push(crate::context::conversation::render_outcome(outcome)?);
    }
    for message in turn.messages.iter().filter(|m| !m.text.is_empty()) {
        lines.push(render_message(message.speaker, &message.text, imported)?);
    }
    Ok(lines.join("\n"))
}

pub(super) fn render_excerpted_at(
    turn: &crate::context::ConversationSemanticTurnAtom,
    completed: Option<&str>,
    max_chars: usize,
    imported: bool,
) -> ContextResult<String> {
    let mut lines = vec![turn_header(turn, completed, imported)];
    if let Some(outcome) = &turn.outcome {
        lines.push(crate::context::conversation::render_outcome(outcome)?);
    }
    if let Some(request) = turn
        .messages
        .iter()
        .find(|message| message.role == butler_turn::conversation::ConversationRole::User)
    {
        lines.push(render_message(
            request.speaker,
            &main_excerpt(request, max_chars),
            imported,
        )?);
    }
    lines.extend(
        turn.messages
            .iter()
            .filter(|message| {
                message.card_answer
                    || message.role == butler_turn::conversation::ConversationRole::System
            })
            .map(|message| format!("{}: {}", message.speaker, main_excerpt(message, max_chars))),
    );
    if let Some(reply) = turn
        .messages
        .iter()
        .rev()
        .find(|message| message.role == butler_turn::conversation::ConversationRole::Assistant)
    {
        lines.push(render_message(
            reply.speaker,
            &main_excerpt(reply, max_chars),
            imported,
        )?);
    }
    let tool_messages = turn
        .messages
        .iter()
        .filter(|message| is_tool_only(message))
        .count();
    if tool_messages > 0 {
        lines.push(format!("tool: [{tool_messages} recorded tool messages]"));
    }
    let hook_messages = turn
        .messages
        .iter()
        .filter(|message| {
            message.role == butler_turn::conversation::ConversationRole::Developer
                && !message.card_answer
        })
        .count();
    if hook_messages > 0 {
        lines.push(format!("developer: [{hook_messages} hook context omitted]"));
    }
    Ok(lines.join("\n"))
}

fn turn_header(
    turn: &crate::context::ConversationSemanticTurnAtom,
    completed: Option<&str>,
    imported: bool,
) -> String {
    let mut header = format!(
        "turn {} status {}",
        turn.turn_id.as_deref().unwrap_or(&turn.id),
        turn.status
    );
    if let Some(completed) = completed {
        header.push_str(&format!(" completed {completed}"));
    }
    if imported {
        header.push_str(" imported");
    }
    header
}

fn render_message(speaker: &str, text: &str, imported: bool) -> ContextResult<String> {
    if imported {
        let quoted = serde_json::to_string(text).map_err(|error| {
            ContextError::new(ContextCode::ContextJsonError, error.to_string()).with_source(error)
        })?;
        Ok(format!("{speaker}: {quoted}"))
    } else {
        Ok(format!("{speaker}: {text}"))
    }
}

pub(super) fn is_tool_only(message: &crate::context::ConversationContextMessage) -> bool {
    !message.parts.is_empty()
        && message.parts.iter().all(|part| {
            matches!(
                part.kind,
                butler_turn::conversation::ConversationPartKind::ToolCall
                    | butler_turn::conversation::ConversationPartKind::ToolResult
            )
        })
}

fn main_excerpt(message: &crate::context::ConversationContextMessage, max_chars: usize) -> String {
    let cost = message.text.encode_utf16().count()
        + message.created_at.encode_utf16().count()
        + message.conversation_message_id.encode_utf16().count()
        + 32;
    if cost <= max_chars {
        return message.text.clone();
    }
    let units = max_chars.saturating_sub(32);
    format!(
        "{}...",
        butler_core::public_text::trim_js_whitespace_end(crate::context::prefix_utf16(
            &message.text,
            units
        ))
    )
}
