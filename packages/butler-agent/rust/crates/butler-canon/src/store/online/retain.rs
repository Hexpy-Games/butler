use super::*;
use crate::store::api::sql::OPEN_MCP_SPEC;

#[derive(Debug)]
pub(super) struct Copied {
    epics: usize,
    plans: usize,
    tags: usize,
    session_links: usize,
    spec_bindings: usize,
    spec_drafts: usize,
}

/// With the upload marker, copy the project's rows before the wipe changes them.
pub(super) fn copy(tx: &Transaction<'_>, ctx: &Context, project: &str) -> Result<Option<Copied>> {
    let link = link_by_project(tx, project)?;
    let Some(import_id) = link.as_ref().and_then(|link| link["import_id"].as_str()) else {
        return Ok(None);
    };
    let mut copied = Copied {
        epics: 0,
        plans: 0,
        tags: 0,
        session_links: 0,
        spec_bindings: 0,
        spec_drafts: 0,
    };
    let insert = |kind: &str, id: &str, row: &Value| {
        tx.execute(
            sql::RETAIN_INSERT,
            params![project, kind, id, row.to_string(), ctx.now, import_id],
        )
    };
    for (kind, statement, id_field, count) in [
        ("epic", sql::RETAIN_EPIC_ROWS, "id", &mut copied.epics),
        ("plan", sql::RETAIN_PLAN_ROWS, "id", &mut copied.plans),
        ("tag", sql::RETAIN_TAG_ROWS, "id", &mut copied.tags),
        (
            "session_link",
            sql::RETAIN_SESSION_LINKS,
            "",
            &mut copied.session_links,
        ),
        (
            "spec_binding",
            sql::RETAIN_SPEC_BINDINGS,
            "node_id",
            &mut copied.spec_bindings,
        ),
    ] {
        for row in rows(tx, statement, [project])? {
            let session_link_id;
            let id = if kind == "session_link" {
                session_link_id =
                    format!("{}/{}", text(&row, "session_id")?, text(&row, "epic_id")?);
                &session_link_id
            } else {
                text(&row, id_field)?
            };
            *count += insert(kind, id, &row)?;
        }
    }
    for epic in rows(tx, sql::RETAIN_EPIC_ROWS, [project])? {
        let id = text(&epic, "id")?;
        let nodes = rows(tx, sql::RETAIN_EPIC_SPEC_NODES, [id])?;
        for target in nodes
            .iter()
            .map(|node| text(node, "node_id"))
            .chain([Ok(id)])
        {
            for draft in rows(tx, OPEN_MCP_SPEC, [target?])? {
                copied.spec_drafts += insert("spec_draft", text(&draft, "id")?, &draft)?;
            }
        }
    }
    Ok(Some(copied))
}

pub(super) fn deleted_event(id: &str, kept: bool) -> Value {
    let mut event = json!({"kind":"work","id":id,"revision":0,"origin":"remote","deleted":true});
    if !kept {
        event["attachments"] = json!([]);
    }
    event
}

pub(super) fn delete(
    tx: &Transaction<'_>,
    project: &str,
    copied: Option<&Copied>,
    unbound: usize,
) -> Result<()> {
    let links = tx.execute(sql::WIPE_SESSION_LINKS, [project])?;
    let epics = tx.execute(sql::DELETE_PROJECT_EPICS, [project])?;
    let plans = tx.execute(sql::DELETE_PROJECT_PLANS, [project])?;
    let tags = tx.execute(sql::DELETE_PROJECT_TAGS, [project])?;
    if let Some(c) = copied
        && (c.epics, c.plans, c.tags, c.session_links, c.spec_bindings)
            != (epics, plans, tags, links, unbound)
    {
        tracing::error!(project, copied = ?c, deleted = ?(epics, plans, tags, links, unbound), "Canon retention copy incomplete");
        return Err(Error::BodyCodec(std::io::Error::other(
            "canon retention copy incomplete",
        )));
    }
    Ok(())
}
