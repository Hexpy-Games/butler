//! Which stored messages the owner may see.
//!
//! Butler-written turn inputs (scheduled runs, canon steps, accepted proposal steps and command events) are hidden:
//! only the initiated user row; their assistant replies stay visible.
//! The queue tray applies the same initiated-message identity filter.
//!
//! A steward's delegated result reaches the parent chat as model input for a
//! turn: it is stored as a `user` message so the turn can read it, but it is
//! shown only through the steward projections, never as a chat bubble.
//!
//! Two markers identify one, both checked at read time so no data migration
//! is needed:
//! - the `subsession_result` control on the turn that owns the message;
//! - for rows written before that control existed, the structured refs the
//!   TypeScript gateway used to recognise them: a `Subsession result` first
//!   line and `Relation ref: relation-<hex>` / `Result ref: steward-result-<hex>`
//!   lines, each at a line start (GLOB cannot match a whole hex id, so the id
//!   must start with four hex digits).
//!
//! The TypeScript gateway filtered these on every message read and on the
//! live `message.created` event; the native cutover dropped that filter.

use rusqlite::{Connection, OptionalExtension};

use super::storage::AppStorageError;

/// SQL predicate, true when a schedule or a connector started the turn and nobody watches it.
/// A turn that only carries the outside-content mark is the user's.
macro_rules! background_run {
    ($controls:literal) => {
        concat!(
            "(COALESCE(json_extract(",
            $controls,
            ",'$.schedule_run.unattended'),0)=1 OR ",
            "COALESCE(json_extract(",
            $controls,
            ",'$.schedule_run.automation_id'),'')<>'')"
        )
    };
}
pub(super) use background_run;

/// SQL predicate, true when the `messages` row aliased `m` is owner-visible.
/// Every public message read (list, window, preview, export, branch context)
/// splices this same text.
macro_rules! owner_visible {
    () => {
        concat!(
            "NOT (m.role='user' AND (\
         (m.text GLOB 'Subsession result'||char(10)||'*' \
          AND m.text GLOB '*'||char(10)||'Relation ref: relation-[0-9a-f][0-9a-f][0-9a-f][0-9a-f]*' \
          AND m.text GLOB '*'||char(10)||'Result ref: steward-result-[0-9a-f][0-9a-f][0-9a-f][0-9a-f]*') \
         OR EXISTS (SELECT 1 FROM app_initiated_messages ci WHERE ci.message_id=m.id AND ci.kind IN ('canon_step','pattern_run','command_event')) \
         OR EXISTS (SELECT 1 FROM turns dt WHERE dt.user_message_id=m.id AND \
         CASE WHEN json_valid(dt.execution_controls_json) \
         THEN json_extract(dt.execution_controls_json,'$.subsession_result') END IS NOT NULL) \
         OR EXISTS (SELECT 1 FROM turns st WHERE st.user_message_id=m.id AND \
         CASE WHEN json_valid(st.execution_controls_json) \
         THEN (",
            $crate::gateway::application::message_visibility::background_run!("st.execution_controls_json"),
            " OR COALESCE(json_extract(st.execution_controls_json,'$.schedule_run.run_id'),'')<>'') END)))"
        )
    };
}
pub(super) use owner_visible;

/// SQL predicate for an imported message aliased `m`.
macro_rules! imported_message {
    () => {
        "EXISTS(SELECT 1 FROM app_agent_session_imports i \
                WHERE i.chat_id=m.chat_id AND m.rowid<=i.through_rowid)"
    };
}
pub(super) use imported_message;

/// SQL predicate for an imported chat aliased `c` with no Butler turn.
macro_rules! untouched_import {
    () => {
        "(EXISTS(SELECT 1 FROM app_agent_session_imports i WHERE i.chat_id=c.id) \
          AND NOT EXISTS(SELECT 1 FROM turns t WHERE t.chat_id=c.id))"
    };
}
pub(super) use untouched_import;

/// True when the message exists but is a delegated result kept off the chat.
pub(super) fn is_delegated_result(
    connection: &Connection,
    message_id: &str,
) -> Result<bool, AppStorageError> {
    let hidden: Option<bool> = connection
        .query_row(
            concat!(
                "SELECT NOT (",
                owner_visible!(),
                ") FROM app_owned_messages m WHERE m.id=?1"
            ),
            [message_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(AppStorageError::sqlite)?;
    Ok(hidden.unwrap_or(false))
}
