use super::super::GuidedTextState;
use butler_turn::btcc::{BtccError, TurnRecord};

const INTRO: &str = "## Earlier steps of this Work\n\nThis Turn continues the Work above. Its earlier Turns in this chat already made the tool calls below, oldest first. Each line gives the tool, its status and its request; a request value longer than 200 bytes is shown as {\"first\":…,\"bytes\":…}. Results are not repeated here. Use these steps before searching memory or chats for something you already did. list_operation_results returns each step that has a stored result with exact_read, and read_operation_results returns its full original request or result. A step marked \"stored_result\":false never recorded a result: its completion is unknown, it cannot be read back and list_operation_results does not list it; inspect its target before repeating a change.";

pub(super) async fn read(
    state: &GuidedTextState,
    turn: &TurnRecord,
) -> Result<Option<String>, BtccError> {
    if !state.work.bound {
        return Ok(None);
    }
    let (total, lines) = state
        .journal
        .earlier_steps_for_prompt(turn.turn_id.clone(), turn.session_id.clone(), 20_000)
        .await
        .map_err(BtccError::from)?;
    if total == 0 {
        return Ok(None);
    }
    let mut section = INTRO.to_owned();
    let omitted = total - lines.len();
    if omitted != 0 {
        section.push_str(&format!(
            "\n{omitted} older steps are not listed here; list_operation_results lists those that have a stored result."
        ));
    }
    if !lines.is_empty() {
        section.push('\n');
        for line in lines.iter().rev() {
            section.push('\n');
            section.push_str(line);
        }
    }
    Ok(Some(section))
}
