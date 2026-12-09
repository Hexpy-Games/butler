//! Read stored, live, and displayed tool steps.
#![allow(
    dead_code,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "E2E helpers shared by several test binaries; test assertions"
)]

use butler_e2e::e2e::{HarnessError, gateway::Gateway};
use rusqlite::{Connection, OpenFlags};
use serde_json::{Value, json};
use std::{collections::HashSet, path::Path};

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Step {
    pub call_id: String,
    pub ord: u32,
    pub name: Option<String>,
    pub label: Option<String>,
    pub input: Option<String>,
    pub status: Option<String>,
    pub started: String,
    pub completed: Option<String>,
}

pub(crate) fn stored_steps(data: &Path, turn: &str) -> Result<Vec<Step>, HarnessError> {
    let db = Connection::open_with_flags(
        data.join("runtime/conversation-store.sqlite"),
        OpenFlags::SQLITE_OPEN_READ_ONLY,
    )?;
    Ok(db.prepare(
        "SELECT tool_call_id, ord, safe_tool_name, safe_label, safe_input_label, status,
                started_at, completed_at FROM conversation_tool_steps WHERE turn_id=?1 ORDER BY ord",
    )?.query_map([turn], |row| Ok(Step {
        call_id: row.get(0)?,
        ord: row.get(1)?,
        name: row.get(2)?,
        label: row.get(3)?,
        input: row.get(4)?,
        status: row.get(5)?,
        started: row.get(6)?,
        completed: row.get(7)?,
    }))?.collect::<rusqlite::Result<_>>()?)
}

pub(crate) fn live_call_ids(data: &Path, turn: &str) -> Result<HashSet<String>, HarnessError> {
    let db = Connection::open_with_flags(
        data.join("agent-runtime/btcc.sqlite"),
        OpenFlags::SQLITE_OPEN_READ_ONLY,
    )?;
    Ok(db
        .prepare(
            "SELECT DISTINCT event_json ->> '$.payload.toolCallId' FROM btcc_progress_events
         WHERE turn_id=?1 AND event_json ->> '$.payload.bridgePhase'='btcc_operation'",
        )?
        .query_map([turn], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

pub(crate) async fn displayed_steps(
    gateway: &Gateway,
    chat: &str,
    turn: &str,
) -> Result<Vec<Value>, HarnessError> {
    let reply = gateway.get(&format!("/messages?chat_id={chat}")).await?;
    assert_eq!(reply.status, 200, "{reply:?}");
    Ok(reply.data()["turn_progress"][turn]["safe_progress_rows"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["bridge_phase"] == "btcc_operation")
        .map(|row| {
            json!([
                row["safe_tool_name"],
                row["safe_input_label"],
                row["state"],
                row["tool_call_id"]
            ])
        })
        .collect())
}
