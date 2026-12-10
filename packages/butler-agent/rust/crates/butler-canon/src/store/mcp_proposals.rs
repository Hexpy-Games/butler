//! MCP spec proposals use the shared resolver without chat bindings.
use super::*;
use rusqlite::params;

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
    let proposal = insert(tx, ctx, project, &input.summary, &json!(changes))?;
    activity::append(tx, ctx, id, "proposal_opened", &input.summary, None)?;
    api::outbox(
        tx,
        ctx,
        "spec_node",
        id,
        node["revision"].as_i64().unwrap_or_default(),
        &json!({"proposal_id":proposal}),
    )?;
    finish(
        tx,
        ctx,
        project,
        &proposal,
        &changes,
        input.can_ask,
        json!({"id":proposal,"spec_id":id,"summary":input.summary}),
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
    let proposal = insert(tx, ctx, project, &input.summary, &json!(changes))?;
    activity::append(tx, ctx, epic, "proposal_opened", &input.summary, None)?;
    api::outbox(
        tx,
        ctx,
        "work",
        epic,
        work["revision"]
            .as_i64()
            .ok_or(Error::Invalid("revision"))?,
        &json!({"proposal_id":proposal}),
    )?;
    finish(
        tx,
        ctx,
        project,
        &proposal,
        &changes,
        input.can_ask,
        json!({"id":proposal,"epic_id":epic,"summary":input.summary}),
    )
}

fn finish(
    tx: &Transaction<'_>,
    ctx: &Context,
    project: &str,
    proposal: &str,
    changes: &[Value],
    can_ask: bool,
    mut base: Value,
) -> Result<Value> {
    if let Some(approval) = proposals::approval::check(tx, changes)? {
        base["approval"] = json!(approval);
        base["state"] = if can_ask {
            json!("open")
        } else {
            proposals::transition(tx, ctx, proposal, "cancelled", None)?;
            json!("cancelled")
        };
    } else {
        let applied = proposals::apply(tx, ctx, proposal, project, None)?;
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
    let pending = rows(
        tx,
        "SELECT id,project_id,changes_json FROM canon_proposals INDEXED BY canon_proposals_mcp_project WHERE source='mcp' AND state='open' ORDER BY project_id,created_at",
        [],
    )?;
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
