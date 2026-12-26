//! Independent canon drafts; no Work lifecycle or execution state is stored here.
pub(super) mod apply;
pub(super) mod approval;
mod operations;
pub mod queries;
mod spec_markdown;
pub mod specs;
mod target;
pub mod view;
use super::*;
pub use apply::apply;
use rusqlite::params;

pub const APPLIED_MESSAGE: &str = "Applied and bound to this conversation. If current Work serves this epic, put its epic_ref in governing_refs in your next replace_work_plan revision. Confirm briefly; do not start Work unless the user asked.";
pub const DRAFT_MESSAGE: &str = "Shown as a draft card. Nothing is written until the user answers on the card or in chat. Say in one short sentence what you drafted; do not list its fields.";

pub fn get(db: &Connection, id: &str) -> Result<Value> {
    let mut row = one(db, queries::GET, [id])?;
    let document: Value = serde_json::from_str(text(&row, "changes_json")?)?;
    row["document"] = if document.is_array() {
        json!({"changes":document})
    } else {
        document
    };
    Ok(row)
}

pub fn create(tx: &Transaction<'_>, ctx: &Context, row: &Value) -> Result<Value> {
    let id = text(row, "id")?;
    let session = text(row, "session_id")?;
    let mut document = row["document"].clone();
    if let Some(changes) = document["changes"].as_array_mut() {
        for change in changes.iter_mut().filter(|c| c["op"] == "epic.delete") {
            change["title"] = read_work(tx, text(change, "id")?)?["title"].clone();
        }
    }
    let changes = document["changes"]
        .as_array()
        .ok_or(Error::Invalid("changes required"))?;
    if changes.is_empty() || text(row, "summary")?.trim().is_empty() {
        return Err(Error::Invalid("summary and changes required"));
    }
    let project = if document["new_name"].is_string() {
        "@new"
    } else {
        row["project_id"].as_str().unwrap_or("@new")
    };
    if let Err(error) = apply::validate(tx, ctx, project, changes) {
        return match error {
            Error::Conflict { current } => Ok(conflict_result(&current)),
            other => Err(other),
        };
    }
    for old in rows(tx, queries::OPEN_SESSION, [session])? {
        transition(tx, ctx, text(&old, "id")?, "superseded", None)?;
    }
    tx.execute(
        queries::INSERT,
        params![
            id,
            session,
            row["source_turn_id"].as_str(),
            row["source_call_id"].as_str(),
            row["project_id"].as_str(),
            row["summary"].as_str(),
            document.to_string(),
            row["created_at"].as_str()
        ],
    )?;
    activity::proposal(tx, ctx, &get(tx, id)?, "proposal_opened")?;
    notify(tx, ctx, &get(tx, id)?)?;
    let mut result = json!({"ok":true,"state":"draft",
        "ask_id":format!("canon:{id}"),"message":DRAFT_MESSAGE});
    if let Some(approval) = approval::check(tx, changes)? {
        result["approval"] = json!(approval);
    }
    Ok(result)
}

fn conflict_result(current: &Value) -> Value {
    json!({"ok":false,"error":{"code":"canon_conflict","message":format!(
        "'{}' changed before this was applied (now revision {}). Nothing was applied. Tell the user in one sentence; read it again before proposing.",
        current["title"].as_str().unwrap_or("Spec"), current["revision"].as_i64().unwrap_or(0))}})
}

pub fn transition(
    tx: &Transaction<'_>,
    ctx: &Context,
    id: &str,
    state: &str,
    by: Option<&str>,
) -> Result<Value> {
    let row = get(tx, id)?;
    if row["state"] != "open" {
        return Ok(row);
    }
    tx.execute(queries::RESOLVE, params![id, state, by, iso(tx, ctx.now)?])?;
    let row = get(tx, id)?;
    if let Some(kind) = match state {
        "applied" => Some("proposal_applied"),
        "cancelled" => Some("proposal_declined"),
        _ => None,
    } {
        activity::proposal(tx, ctx, &row, kind)?;
    }
    notify(tx, ctx, &row)?;
    Ok(row)
}

/// Removes the drafts of a deleted chat that nobody accepted. Applied ones are
/// the epic's history and stay.
pub(super) fn discard_session_drafts(
    tx: &Transaction<'_>,
    ctx: &Context,
    session: &str,
) -> Result<()> {
    let open: Vec<String> = tx
        .prepare(queries::OPEN_SESSION)?
        .query_map([session], |row| row.get("id"))?
        .collect::<rusqlite::Result<_>>()?;
    tx.execute(
        "DELETE FROM canon_proposals WHERE session_id=?1 AND source='chat' AND state<>'applied'",
        [session],
    )?;
    // An open window drops the card of a draft that closed.
    for id in open {
        let row = json!({"id":id,"session_id":session,"source":"chat","state":"cancelled"});
        notify(tx, ctx, &row)?;
    }
    Ok(())
}

pub fn bind(tx: &Transaction<'_>, ctx: &Context, epic: &str, session: &str) -> Result<()> {
    super::entities::bind_session_with_home(tx, ctx, epic, session, false)
}

pub(super) fn iso(db: &Connection, now: i64) -> Result<String> {
    Ok(db.query_row(
        "SELECT strftime('%Y-%m-%dT%H:%M:%fZ',?1/1000.0,'unixepoch')",
        [now],
        |r| r.get(0),
    )?)
}
fn notify(tx: &Transaction<'_>, ctx: &Context, row: &Value) -> Result<()> {
    if row["source"] == "mcp" {
        for change in row["document"]["changes"].as_array().into_iter().flatten() {
            let id = text(change, "id")?;
            let (kind, target) = if change["op"] == "spec.create" {
                ("work", read_work(tx, id))
            } else {
                ("spec_node", one(tx, super::sql::NODE, [id]))
            };
            let target = match target {
                Ok(target) => target,
                Err(Error::NotFound) => continue,
                Err(error) => return Err(error),
            };
            api::outbox(
                tx,
                ctx,
                kind,
                id,
                target["revision"]
                    .as_i64()
                    .ok_or(Error::Invalid("revision"))?,
                &json!({"proposal_id":row["id"]}),
            )?;
        }
        return Ok(());
    }
    let count: i64 = tx.query_row(queries::COUNT, [text(row, "session_id")?], |r| r.get(0))?;
    let payload = json!({"session_id":row["session_id"],"ask_id":format!("canon:{}",text(row,"id")?),
        "proposal_id":row["id"],"kind":"canon_proposal","state":row["state"],"open_count":count});
    tx.execute(
        super::sql::OUTBOX,
        params!["pending_asks.changed", payload.to_string(), ctx.now],
    )?;
    Ok(())
}

/// Card selection changes the target only while the draft is open.
pub fn select_target(
    tx: &Transaction<'_>,
    id: &str,
    project: Option<&str>,
    name: Option<&str>,
) -> Result<Value> {
    let row = get(tx, id)?;
    if row["state"] != "open" {
        return Err(Error::Invalid("proposal is no longer open"));
    }
    let mut doc = row["document"].clone();
    let linked = doc["changes"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|c| c.get("branches").is_some() || c.get("commits").is_some());
    if linked && (project != row["project_id"].as_str() || name.is_some()) {
        return Err(Error::Invalid("linked branches fix the project"));
    }
    doc["new_name"] = json!(name);
    let changes = doc["changes"]
        .as_array_mut()
        .ok_or(Error::Invalid("changes required"))?;
    changes.retain(|c| c["op"] != "project.create");
    if let Some(name) = name {
        changes.insert(
            0,
            json!({"op":"project.create","name":name,"project_ref":"@new"}),
        );
    }
    tx.execute(
        "UPDATE canon_proposals SET project_id=?2,changes_json=?3 WHERE id=?1",
        params![id, project, doc.to_string()],
    )?;
    get(tx, id)
}
pub fn turn_cards(db: &Connection, turns: &[String]) -> Result<Vec<Value>> {
    let mut result = Vec::new();
    let mut stmt = db.prepare(queries::TURN)?;
    for turn in turns {
        let ids = stmt
            .query_map([turn], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        for id in ids {
            let row = get(db, &id)?;
            let epic_ids = if row["state"] == "applied" {
                view::resolved_changes(&row)?
                    .into_iter()
                    .filter(|c| {
                        matches!(
                            c["op"].as_str(),
                            Some("epic.create" | "epic.edit" | "epic.move")
                        )
                    })
                    .filter_map(|c| c["id"].as_str().map(str::to_owned))
                    .collect::<Vec<_>>()
            } else {
                Vec::new()
            };
            result.push(json!({"proposal_id":id,"turn_id":turn,"source_call_id":row["source_call_id"],"epic_ids":epic_ids}));
        }
    }
    Ok(result)
}
