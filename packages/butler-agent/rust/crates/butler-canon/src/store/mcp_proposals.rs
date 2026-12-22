//! MCP spec proposals use the shared resolver without chat bindings.
use super::*;
use rusqlite::params;
use std::collections::HashMap;

pub fn spec(db: &Connection, id: &str) -> Result<Value> {
    let node = read_canon_spec(db, id)?;
    Ok(
        json!({"id":id,"title":node["concern_id"],"revision":node["revision"],"body":node["body"],"criteria":node.get("criteria").cloned().unwrap_or(json!([]))}),
    )
}
pub fn create(tx: &Transaction<'_>, ctx: &Context, id: &str, input: Value) -> Result<Value> {
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Input {
        base_revision: i64,
        body: String,
        summary: String,
        #[serde(default)]
        can_ask: bool,
    }
    let input: Input =
        serde_json::from_value(input).map_err(|_| Error::Invalid("invalid request fields"))?;
    if input.summary.trim().is_empty() {
        return Err(Error::Invalid("summary required"));
    }
    let node = read_canon_spec(tx, id)?;
    cas(&node, "revision", input.base_revision)?;
    let project = text(&node, "scope_ref")?;
    let changes = [
        json!({"op":"spec.edit","id":id,"expected_revision":input.base_revision,"body":input.body}),
    ];
    proposals::apply::validate(tx, ctx, project, &changes)?;
    finish(
        tx,
        ctx,
        project,
        &node,
        &changes,
        input.can_ask,
        &input.summary,
    )
}
pub fn create_spec(tx: &Transaction<'_>, ctx: &Context, epic: &str, input: Value) -> Result<Value> {
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Input {
        body: String,
        summary: String,
        #[serde(default)]
        can_ask: bool,
    }
    let input: Input =
        serde_json::from_value(input).map_err(|_| Error::Invalid("invalid request fields"))?;
    if input.summary.trim().is_empty() {
        return Err(Error::Invalid("summary required"));
    }
    let work = read_work(tx, epic)?;
    let project = text(&work, "project_id")?;
    let changes = [json!({"op":"spec.create","id":epic,"body":input.body})];
    proposals::apply::validate(tx, ctx, project, &changes)?;
    finish(
        tx,
        ctx,
        project,
        &work,
        &changes,
        input.can_ask,
        &input.summary,
    )
}

fn finish(
    tx: &Transaction<'_>,
    ctx: &Context,
    project: &str,
    target: &Value,
    changes: &[Value],
    can_ask: bool,
    summary: &str,
) -> Result<Value> {
    let id = text(&changes[0], "id")?;
    let editing = changes[0]["op"] == "spec.edit";
    let document = json!(changes);
    let approval = proposals::approval::check(tx, changes)?;
    let awaits_app = !can_ask && approval.is_some();
    if awaits_app && editing && target["epic_id"].is_null() {
        return Err(Error::Invalid(
            "this spec has no epic, so the change cannot be approved in the app",
        ));
    }

    let mut matching = None;
    let mut older = Vec::new();
    if !can_ask {
        for row in rows(tx, api::sql::OPEN_MCP_SPEC, [id])? {
            if row["awaits_app"] != 1 {
                continue;
            }
            let actor: Value = serde_json::from_str(text(&row, "actor_json")?)?;
            if actor["client"] != ctx.actor["client"] {
                continue;
            }
            let stored: Value = serde_json::from_str(text(&row, "changes_json")?)?;
            if stored == document {
                matching = Some(row);
                break;
            }
            if awaits_app && editing {
                older.push(text(&row, "id")?.to_owned());
            }
        }
    }
    let mut base = json!({"state":"open","summary":summary});
    base[if editing { "spec_id" } else { "epic_id" }] = json!(id);
    let proposal = if let Some(row) = matching {
        base["summary"] = row["summary"].clone();
        text(&row, "id")?.to_owned()
    } else {
        let proposal = insert(tx, ctx, project, summary, &document)?;
        if awaits_app {
            for id in older {
                proposals::transition(tx, ctx, &id, "superseded", None)?;
            }
            tx.execute(
                "UPDATE canon_proposals SET awaits_app=1 WHERE id=?1",
                [&proposal],
            )?;
        }
        activity::append(tx, ctx, id, "proposal_opened", summary, None)?;
        let kind = if editing { "spec_node" } else { "work" };
        let revision = target["revision"]
            .as_i64()
            .ok_or(Error::Invalid("revision"))?;
        let payload = json!({"proposal_id":proposal});
        api::outbox(tx, ctx, kind, id, revision, &payload)?;
        proposal
    };
    base["id"] = json!(proposal);
    if let Some(approval) = approval {
        base["approval"] = json!(approval);
        if awaits_app {
            base["awaits_app"] = json!(true);
        }
    } else {
        let applied = proposals::apply(tx, ctx, &proposal, project, None)?;
        base["state"] = json!("applied");
        base["spec_id"] = applied["applied"][0]["id"].clone();
        base["revision"] = applied["applied"][0]["revision"].clone();
    }
    Ok(base)
}

fn insert(
    tx: &Transaction<'_>,
    ctx: &Context,
    project: &str,
    summary: &str,
    changes: &Value,
) -> Result<String> {
    let proposal =
        crate::work_ids::IdGenerator::global_next(crate::work_ids::IdKind::Proposal, ctx.now)?;
    tx.execute("INSERT INTO canon_proposals(id,project_id,summary,changes_json,state,created_at,source,actor_json) VALUES(?1,?2,?3,?4,'open',?5,'mcp',?6)",
        params![proposal,project,summary,changes.to_string(),proposals::iso(tx,ctx.now)?,ctx.actor.to_string()])?;
    Ok(proposal)
}

pub fn settle(tx: &Transaction<'_>, ctx: &Context) -> Result<Value> {
    // Startup-only pass over a partial index.
    let pending = rows(tx, api::sql::SETTLE_MCP_SPEC, [])?;
    let (mut applied, mut cancelled, mut stale) = (0, 0, 0);
    for row in pending {
        let id = text(&row, "id")?;
        let project = text(&row, "project_id")?;
        let changes: Vec<Value> = serde_json::from_str(text(&row, "changes_json")?)?;
        if proposals::approval::check(tx, &changes)?.is_some() {
            proposals::transition(tx, ctx, id, "cancelled", None)?;
            cancelled += 1;
        } else {
            match proposals::apply(tx, ctx, id, project, None) {
                Ok(result) if result["state"] == "applied" => applied += 1,
                Ok(_) => stale += 1,
                Err(_) => {
                    proposals::transition(tx, ctx, id, "stale", None)?;
                    stale += 1;
                }
            }
        }
    }
    Ok(json!({"applied":applied,"cancelled":cancelled,"stale":stale}))
}

pub fn open_counts(db: &Connection, project_id: &str) -> Result<HashMap<String, u32>> {
    let mut stmt = db.prepare(api::sql::OPEN_MCP_SPEC_COUNTS)?;
    Ok(stmt
        .query_map([project_id], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?)
}

pub fn open(db: &Connection, epic: &str) -> Result<Value> {
    read_work(db, epic)?;
    let nodes = rows(db, api::sql::EPIC_CANON_SPEC_IDS, [epic])?;
    let mut result = Vec::new();
    for node in nodes {
        let id = text(&node, "node_id")?;
        let proposals = rows(db, api::sql::WAITING_MCP_SPEC, [id])?;
        if proposals.is_empty() {
            continue;
        }
        let node = read_canon_spec(db, id)?;
        for row in proposals {
            let changes: Vec<Value> = serde_json::from_str(text(&row, "changes_json")?)?;
            let change = changes
                .first()
                .ok_or(Error::Invalid("proposal changes required"))?;
            result.push(json!({"id":row["id"],"spec_id":id,"summary":row["summary"],"base_revision":change["expected_revision"],
                "current_body":node["body"],"proposed_body":change["body"],"actor":serde_json::from_str::<Value>(text(&row,"actor_json")?)?,"created_at":row["created_at"]}));
        }
    }
    for row in rows(db, api::sql::WAITING_MCP_SPEC, [epic])? {
        let changes: Vec<Value> = serde_json::from_str(text(&row, "changes_json")?)?;
        let change = changes
            .first()
            .ok_or(Error::Invalid("proposal changes required"))?;
        result.push(json!({"id":row["id"],"spec_id":null,"summary":row["summary"],"base_revision":null,
            "current_body":null,"proposed_body":change["body"],"actor":serde_json::from_str::<Value>(text(&row,"actor_json")?)?,"created_at":row["created_at"]}));
    }
    result.sort_by(|a, b| {
        b["created_at"]
            .as_str()
            .cmp(&a["created_at"].as_str())
            .then_with(|| b["id"].as_str().cmp(&a["id"].as_str()))
    });
    Ok(json!(result))
}
