//! Canon online: project↔space links and the id-only placeholder rows that let local
//! relations (work links, session links, queue, intents, spec binding) point at server
//! 과제. Every canon row of a linked project is a placeholder; its content is on the server.
use super::*;
use rusqlite::params;
use std::collections::HashSet;

pub mod sql;

/// Plan, 과제 and tag ids, from server responses.
#[derive(Debug, Default)]
pub struct Ids {
    pub plans: Vec<String>,
    pub epics: Vec<String>,
    pub tags: Vec<String>,
}
fn id_of(item: &Value) -> Option<String> {
    item["id"].as_str().map(str::to_owned)
}
fn ids_in(list: &Value) -> Vec<String> {
    list.as_array()
        .into_iter()
        .flatten()
        .filter_map(id_of)
        .collect()
}
impl Ids {
    /// Every id of a space, from its `canon` overview and `tags` list.
    pub fn of(canon: &Value, tags: &Value) -> Self {
        let plans: Vec<&Value> = canon["plans"].as_array().into_iter().flatten().collect();
        let works = plans
            .iter()
            .flat_map(|plan| plan["works"].as_array().into_iter().flatten());
        Self {
            plans: plans.iter().filter_map(|plan| id_of(plan)).collect(),
            epics: canon["backlog"]
                .as_array()
                .into_iter()
                .flatten()
                .chain(works)
                .filter_map(id_of)
                .collect(),
            tags: ids_in(tags),
        }
    }
    /// The ids a read response lists. `delegated` = MCP shapes (server spec §6.6).
    pub fn read(resource: &str, delegated: bool, data: &Value) -> Self {
        match (resource, delegated) {
            ("canon", false) => Self::of(data, &Value::Null),
            ("canon" | "plan", true) | ("list", _) => Self {
                plans: ids_in(&data["plans"]),
                epics: ids_in(&data["epics"]),
                ..Self::default()
            },
            ("plan", false) => Self {
                plans: id_of(data).into_iter().collect(),
                epics: ids_in(&data["works"]),
                ..Self::default()
            },
            ("epic", _) => Self {
                epics: id_of(data).into_iter().collect(),
                ..Self::default()
            },
            ("tags", _) => Self {
                tags: ids_in(data),
                ..Self::default()
            },
            _ => Self::default(),
        }
    }
}
/// Newest placeholder rowids before a reconcile's server reads (see `reconcile`).
#[derive(Debug, Default, Clone, Copy)]
pub struct Marks {
    pub plans: i64,
    pub epics: i64,
    pub tags: i64,
}
pub fn marks(db: &Connection) -> Result<Marks> {
    Ok(db.query_row(sql::MARKS, [], |r| {
        Ok(Marks {
            plans: r.get(0)?,
            epics: r.get(1)?,
            tags: r.get(2)?,
        })
    })?)
}
/// What linking found inside its transaction.
#[derive(Debug, PartialEq, Eq)]
pub enum Linked {
    Done,
    AlreadyLinked,
    NotEmpty,
}

fn ids(db: &Connection, statement: &str, project: &str) -> Result<Vec<String>> {
    Ok(db
        .prepare(statement)?
        .query_map([project], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}
fn id_rows(db: &Connection, statement: &str, project: &str) -> Result<Vec<(String, i64)>> {
    Ok(db
        .prepare(statement)?
        .query_map([project], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?)
}
pub fn links(db: &Connection) -> Result<Vec<Value>> {
    rows(db, sql::LINKS, [])
}
pub fn link_by_project(db: &Connection, project: &str) -> Result<Option<Value>> {
    Ok(rows(db, sql::LINK, [project])?.into_iter().next())
}
pub fn link_by_space(db: &Connection, space: &str) -> Result<Option<Value>> {
    Ok(rows(db, sql::LINK_BY_SPACE, [space])?.into_iter().next())
}
fn linked(db: &Connection, project: &str) -> Result<bool> {
    Ok(link_by_project(db, project)?.is_some_and(|link| link["state"] == "linked"))
}
/// Whether the request's project is linked now (inside a local write transaction).
pub fn linked_scope(db: &Connection, resource: super::api::Resource, id: &str) -> Result<bool> {
    match super::api::project_scope(db, resource, id) {
        Ok(project) => linked(db, &project),
        Err(Error::NotFound) => Ok(false),
        Err(error) => Err(error),
    }
}
/// Any canon row (content or placeholder) in the project.
pub fn project_used(db: &Connection, project: &str) -> Result<bool> {
    Ok(db.query_row(sql::PROJECT_USED, [project], |r| r.get(0))?)
}
/// Links an empty project; checks emptiness in this transaction (the caller's pre-check is only a fast path).
pub fn link(
    tx: &Transaction<'_>,
    project: &str,
    space: &str,
    account: &str,
    role: &str,
    now: i64,
) -> Result<Linked> {
    if link_by_project(tx, project)?.is_some() || link_by_space(tx, space)?.is_some() {
        return Ok(Linked::AlreadyLinked);
    }
    if project_used(tx, project)? {
        return Ok(Linked::NotEmpty);
    }
    tx.execute(
        sql::INSERT_LINK,
        params![project, space, account, role, now],
    )?;
    Ok(Linked::Done)
}
pub fn set_role(tx: &Transaction<'_>, space: &str, role: &str) -> Result<()> {
    tx.execute(sql::SET_ROLE, params![space, role])?;
    Ok(())
}
/// Removed, or the space is gone: the project's Canon becomes empty here; the link row stays, detached.
pub fn detach(tx: &Transaction<'_>, ctx: &Context, space: &str) -> Result<()> {
    let Some(link) = link_by_space(tx, space)? else {
        return Ok(());
    };
    wipe(tx, ctx, text(&link, "project_id")?)?;
    tx.execute(sql::SET_STATE, params![space, "detached"])?;
    Ok(())
}
/// Leave, turn sharing off, or forget a detached link: empty the project and drop the link.
pub fn forget(tx: &Transaction<'_>, ctx: &Context, project: &str) -> Result<()> {
    wipe(tx, ctx, project)?;
    tx.execute(sql::DELETE_LINK, [project])?;
    Ok(())
}
/// The link ended: one project-scoped pass, children before parents (FKs are ON). The queue
/// engine is not run, so no step starts. User-visible state follows a local delete: per 과제,
/// open MCP spec drafts go stale and hold/take panels are settled as deleted (the same
/// `stale_spec_drafts` / `settle_panels` calls; settling also removes the 과제's pending step
/// intents). A running step gets its cancellation recorded (the statement the queue's take path
/// uses, queue/operations.rs). Cancellation rows are kept, as a local delete keeps them.
/// App DB rows (conversation links, sidebar order, file refs) go when the relay
/// publishes the per-과제 deleted events (sessions::canon::epic_deleted, files::replace).
fn wipe(tx: &Transaction<'_>, ctx: &Context, project: &str) -> Result<()> {
    let epics = ids(tx, sql::EPIC_ROWS, project)?;
    let sessions = ids(tx, sql::WIPE_SESSIONS, project)?;
    for id in &epics {
        super::api::stale_spec_drafts(tx, ctx, id)?;
        super::api::settle_panels(tx, ctx, id)?;
        tx.execute(sql::WIPE_WORK_INTENTS, [id])?;
    }
    for statement in [
        sql::WIPE_RUNNING,
        sql::WIPE_HOLDS,
        sql::WIPE_QUEUE,
        sql::WIPE_WORK_LINKS,
        sql::WIPE_SESSION_LINKS,
    ] {
        tx.execute(statement, [project])?;
    }
    tx.execute(sql::WIPE_SPEC_BINDINGS, params![project, ctx.now])?;
    for session in &sessions {
        tx.execute(sql::WIPE_EMPTY_CHAINS, [session])?;
        let revision: i64 = tx.query_row(sql::QUEUE_HEAD, [session], |r| r.get(0))?;
        let payload = json!({"session_id":session,"graph_revision":revision});
        tx.execute(
            super::sql::OUTBOX,
            params!["canon.queue_changed", payload.to_string(), ctx.now],
        )?;
    }
    for id in &epics {
        changed(
            tx,
            ctx.now,
            project,
            json!({"kind":"work","id":id,"revision":0,"origin":"remote","deleted":true,"attachments":[]}),
        )?;
    }
    tx.execute(sql::DELETE_PROJECT_EPICS, [project])?;
    tx.execute(sql::DELETE_PROJECT_PLANS, [project])?;
    tx.execute(sql::DELETE_PROJECT_TAGS, [project])?;
    // `ended` tells the UI the project is no longer online (canonEvents.ts stops gating it).
    changed(
        tx,
        ctx.now,
        project,
        json!({"kind":"all","id":project,"revision":0,"origin":"remote","ended":true}),
    )
}
/// Inserts the id placeholder if absent; `kind` is "plan", "work" or "tag". An id that is already
/// a row of another project is skipped: by-id requests keep resolving to that project.
fn put(tx: &Transaction<'_>, kind: &str, project: &str, id: &str) -> Result<()> {
    let (statement, owner) = match kind {
        "plan" => (sql::PUT_PLAN, sql::PLAN_OWNER),
        "work" => (sql::PUT_EPIC, sql::EPIC_OWNER),
        "tag" => (sql::PUT_TAG, sql::TAG_OWNER),
        _ => return Ok(()),
    };
    if tx.execute(statement, params![id, project])? == 0
        && tx.query_row(owner, [id], |r| r.get::<_, String>(0))? != project
    {
        tracing::debug!(
            kind,
            id,
            "Canon online id is a row of another project; skipped"
        );
    }
    Ok(())
}
/// One 과제 removed on the server: the same local cleanup as a local delete, then its placeholder.
/// A step running here gets its cancellation recorded first, as `wipe` does (WIPE_RUNNING).
fn forget_epic(
    tx: &Transaction<'_>,
    ctx: &Context,
    project: &str,
    id: &str,
    revision: i64,
    origin: &str,
) -> Result<()> {
    if rows(tx, sql::EPIC_IN_PROJECT, params![id, project])?.is_empty() {
        return Ok(());
    }
    super::api::stale_spec_drafts(tx, ctx, id)?;
    changed(
        tx,
        ctx.now,
        project,
        json!({"kind":"work","id":id,"revision":revision,"origin":origin,"deleted":true,"attachments":[]}),
    )?;
    tx.execute(sql::FORGET_RUNNING, [id])?;
    super::api::epic_relations(tx, ctx, id)?;
    tx.execute(sql::DELETE_EPIC, params![id, project])?;
    Ok(())
}
/// One `canon.changed` outbox row; the relay publishes it like a local write's. `online: true`
/// tells the UI to apply the shared-project refetch floor (UI/app/canonEvents.ts).
fn changed(tx: &Transaction<'_>, now: i64, project: &str, mut payload: Value) -> Result<()> {
    payload["project_id"] = json!(project);
    payload["online"] = json!(true);
    tx.execute(
        super::sql::OUTBOX,
        params!["canon.changed", payload.to_string(), now],
    )?;
    Ok(())
}

/// Ids a read listed that have no placeholder yet. Cost: for each kind with ids in the response, one
/// indexed range read of the project's placeholder ids (bounded by the space caps: 500 plans,
/// 5,000 과제, 200 tags); a kind with no ids is skipped, and an empty response reads nothing. No write.
pub fn missing(db: &Connection, project: &str, seen: &Ids) -> Result<Ids> {
    let absent = |statement: &str, list: &[String]| -> Result<Vec<String>> {
        if list.is_empty() {
            return Ok(Vec::new());
        }
        let have: HashSet<String> = id_rows(db, statement, project)?
            .into_iter()
            .map(|(id, _)| id)
            .collect();
        Ok(list
            .iter()
            .filter(|id| !have.contains(*id))
            .cloned()
            .collect())
    };
    Ok(Ids {
        plans: absent(sql::PLAN_ROWS, &seen.plans)?,
        epics: absent(sql::EPIC_ROWS, &seen.epics)?,
        tags: absent(sql::TAG_ROWS, &seen.tags)?,
    })
}
/// Inserts placeholders for read ids (insert only; never deletes). Writes nothing unless still linked.
pub fn ensure(tx: &Transaction<'_>, project: &str, add: &Ids) -> Result<()> {
    if !linked(tx, project)? {
        return Ok(());
    }
    for (kind, list) in [
        ("plan", &add.plans),
        ("work", &add.epics),
        ("tag", &add.tags),
    ] {
        for id in list {
            put(tx, kind, project, id)?;
        }
    }
    Ok(())
}

/// Placeholders and change events after this device's own successful server write.
/// `resource` is the server resource name; `data` is the server's response.
pub fn wrote(
    tx: &Transaction<'_>,
    ctx: &Context,
    project: &str,
    origin: &str,
    resource: &str,
    input: &Value,
    data: &Value,
) -> Result<()> {
    if !linked(tx, project)? {
        return Ok(());
    }
    let id = data["id"].as_str().unwrap_or(project);
    let revision = data["revision"].as_i64().unwrap_or(0);
    let event = |kind: &str, id: &str, revision: i64| json!({"kind":kind,"id":id,"revision":revision,"origin":origin});
    match resource {
        "create_plan" | "create_tag" | "create_epic" => {
            let kind = match resource {
                "create_plan" => "plan",
                "create_tag" => "tag",
                _ => "work",
            };
            put(tx, kind, project, id)?;
            changed(tx, ctx.now, project, event(kind, id, revision))
        }
        "edit_plan" | "plan_order" => changed(tx, ctx.now, project, event("plan", id, revision)),
        "edit_tag" => changed(tx, ctx.now, project, event("tag", id, revision)),
        "edit_epic" => changed(tx, ctx.now, project, event("work", id, revision)),
        "delete_epic" => forget_epic(
            tx,
            ctx,
            project,
            id,
            input["expected_revision"].as_i64().unwrap_or(0),
            origin,
        ),
        "backlog_order" => {
            let revision = data["backlog_revision"].as_i64().unwrap_or(0);
            changed(tx, ctx.now, project, event("backlog", project, revision))
        }
        "delete_tag" => {
            tx.execute(sql::DELETE_TAG, params![id, project])?;
            changed(tx, ctx.now, project, event("tag", id, 0))
        }
        "comment" => changed(tx, ctx.now, project, event("activity", id, 0)),
        _ => Ok(()),
    }
}

/// A `changed` frame from the space. Returns true when the frame asks for a full refetch
/// (`all`), which the caller answers with a reconcile. Writes nothing unless still linked.
/// `own` = this device wrote it: `wrote` already emitted its events, so only placeholder and
/// delete upkeep runs, and a delete emits only when this frame is what removed the row.
pub fn apply_frame(
    tx: &Transaction<'_>,
    ctx: &Context,
    project: &str,
    changes: &[Value],
    own: bool,
) -> Result<bool> {
    if !linked(tx, project)? {
        return Ok(false);
    }
    let mut all = false;
    for change in changes {
        let (Some(kind), Some(id)) = (change["kind"].as_str(), change["id"].as_str()) else {
            continue;
        };
        let revision = change["revision"].as_i64().unwrap_or(0);
        all |= kind == "all";
        let emit = match (kind, change["deleted"] == true) {
            ("work", true) => {
                forget_epic(tx, ctx, project, id, revision, "remote")?;
                false
            }
            ("tag", true) => tx.execute(sql::DELETE_TAG, params![id, project])? > 0 || !own,
            ("work" | "plan" | "tag", false) => {
                put(tx, kind, project, id)?;
                !own
            }
            ("backlog" | "activity", _) => !own,
            _ => false,
        };
        if emit {
            let id = if kind == "backlog" { project } else { id };
            let event = json!({"kind":kind,"id":id,"revision":revision,"origin":"remote"});
            changed(tx, ctx.now, project, event)?;
        }
    }
    Ok(all)
}

/// Placeholders become the space's ids, then one project-wide refetch event. Only rows that
/// existed before the server reads began (rowid ≤ `marks`) can be removed: a placeholder
/// inserted meanwhile (own write, frame, read) is newer than the reads and stays. New rows
/// get MAX(rowid)+1, so they are above the mark unless the newest row was deleted in that
/// window; a placeholder lost that way is re-inserted by the next read or frame.
/// Writes nothing unless still linked.
pub fn reconcile(
    tx: &Transaction<'_>,
    ctx: &Context,
    project: &str,
    want: &Ids,
    marks: Marks,
) -> Result<()> {
    if !linked(tx, project)? {
        return Ok(());
    }
    for (kind, statement, list, mark) in [
        ("plan", sql::PLAN_ROWS, &want.plans, marks.plans),
        ("work", sql::EPIC_ROWS, &want.epics, marks.epics),
        ("tag", sql::TAG_ROWS, &want.tags, marks.tags),
    ] {
        let have = id_rows(tx, statement, project)?;
        let known: HashSet<&str> = have.iter().map(|(id, _)| id.as_str()).collect();
        let wanted: HashSet<&str> = list.iter().map(String::as_str).collect();
        for id in list.iter().filter(|id| !known.contains(id.as_str())) {
            put(tx, kind, project, id)?;
        }
        for (id, _) in have
            .iter()
            .filter(|(id, row)| *row <= mark && !wanted.contains(id.as_str()))
        {
            match kind {
                "work" => forget_epic(tx, ctx, project, id, 0, "remote")?,
                "plan" => {
                    tx.execute(sql::DELETE_PLAN, params![id, project])?;
                }
                _ => {
                    tx.execute(sql::DELETE_TAG, params![id, project])?;
                }
            }
        }
    }
    changed(
        tx,
        ctx.now,
        project,
        json!({"kind":"all","id":project,"revision":0,"origin":"remote"}),
    )
}

/// Session links on server cards and details (`home_session_id`, `session_ids`,
/// `sessions`), as the local reads add them (api/reads.rs `public_work`).
pub fn sessions(db: &Connection, value: &mut Value) -> Result<()> {
    if let Some(items) = value.as_array_mut() {
        for item in items {
            sessions(db, item)?;
        }
    } else if let Some(object) = value.as_object_mut() {
        if object.contains_key("canon_status") && object.contains_key("session_ids") {
            let id = object
                .get("id")
                .and_then(Value::as_str)
                .ok_or(Error::Invalid("epic id"))?
                .to_owned();
            let links = rows(db, super::sql::EPIC_SESSIONS, [&id])?;
            let home = links
                .iter()
                .find(|s| s["is_home"] == 1)
                .map(|s| s["session_id"].clone());
            let ids = json!(links.iter().map(|s| &s["session_id"]).collect::<Vec<_>>());
            object.insert("home_session_id".into(), home.unwrap_or(Value::Null));
            object.insert("session_ids".into(), ids);
            object.insert("sessions".into(), json!(links));
        }
        for key in ["backlog", "plans", "works"] {
            if let Some(child) = object.get_mut(key) {
                sessions(db, child)?;
            }
        }
    }
    Ok(())
}
