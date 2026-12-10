use super::{super::specs::Criterion, *};
use serde::Serialize;

#[derive(Default, Serialize)]
pub(in crate::store) struct Reasons {
    epic_status: Option<String>,
    removed: Vec<String>,
    changed: Vec<String>,
}

impl Reasons {
    pub(in crate::store) fn is_empty(&self) -> bool {
        self.epic_status.is_none() && self.removed.is_empty() && self.changed.is_empty()
    }
}

pub(in crate::store) fn reasons(
    epic_status: &str,
    active: &[Criterion],
    proposed: &[Criterion],
) -> Reasons {
    let mut reasons = Reasons {
        epic_status: matches!(epic_status, "done" | "cancelled").then(|| epic_status.to_owned()),
        ..Reasons::default()
    };
    for criterion in active {
        match proposed
            .iter()
            .find(|candidate| candidate.id == criterion.id)
        {
            None => reasons.removed.push(criterion.id.clone()),
            Some(candidate) if candidate.text != criterion.text => {
                reasons.changed.push(criterion.id.clone());
            }
            Some(_) => {}
        }
    }
    reasons
}

#[derive(Serialize)]
pub(in crate::store) struct Approval {
    op: String,
    spec_id: Option<String>,
    spec_title: String,
    #[serde(flatten)]
    reasons: Reasons,
}

pub(in crate::store) fn check(db: &Connection, changes: &[Value]) -> Result<Option<Approval>> {
    for change in changes {
        let Some(op @ ("spec.edit" | "spec.create")) = change["op"].as_str() else {
            continue;
        };
        let (Some(id), Some(body)) = (change["id"].as_str(), change["body"].as_str()) else {
            continue;
        };
        let Ok(parsed) = spec_markdown::parse(body) else {
            continue;
        };
        let mut active = Vec::new();
        let node = if op == "spec.edit" {
            match one(db, super::super::sql::NODE, [id]) {
                Ok(node) => Some(node),
                Err(Error::NotFound) => continue,
                Err(error) => return Err(error),
            }
        } else {
            None
        };
        let (epic_id, title) = if let Some(node) = &node {
            if let Some(revision) = node["active_revision"].as_i64() {
                for row in rows(
                    db,
                    super::super::api::sql::SPEC_CRITERIA,
                    params![id, revision],
                )? {
                    active.push(Criterion {
                        id: text(&row, "criterion_id")?.into(),
                        text: text(&row, "text")?.into(),
                        part_id: text(&row, "part_id")?.into(),
                    });
                }
            }
            (node["epic_id"].as_str(), text(node, "concern_id")?)
        } else {
            let Some(title) = parsed.title else {
                continue;
            };
            (Some(id), title)
        };
        let epic = match epic_id.map(|id| read_work(db, id)).transpose() {
            Ok(epic) => epic,
            Err(Error::NotFound) => continue,
            Err(error) => return Err(error),
        };
        let status = epic.as_ref().and_then(|row| row["canon_status"].as_str());
        let reasons = reasons(status.unwrap_or_default(), &active, &parsed.criteria);
        if !reasons.is_empty() {
            return Ok(Some(Approval {
                op: op.into(),
                spec_id: node.is_some().then(|| id.to_owned()),
                spec_title: title.into(),
                reasons,
            }));
        }
    }
    Ok(None)
}
