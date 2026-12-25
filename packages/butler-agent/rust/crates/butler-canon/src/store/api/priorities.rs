//! Per-project priority levels, executed on the owning storage lane.
use super::*;
use rusqlite::params;
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Level {
    level: i64,
    name: String,
}
pub(super) fn list(db: &Connection, project: &str) -> Result<Value> {
    let (levels, revision) = match rows(db, sql::PRIORITIES, [project])?.first() {
        Some(row) => (serde_json::from_str(text(row, "levels")?)?, revision(row)?),
        None => {
            let levels = (0..4)
                .map(|level| Level {
                    level,
                    name: String::new(),
                })
                .collect::<Vec<_>>();
            (levels, 0)
        }
    };
    Ok(json!({"project_id":project,"levels":levels,"revision":revision}))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PriorityEdit {
    expected_revision: i64,
    levels: Vec<Level>,
}
fn validate(levels: &[Level]) -> Result<()> {
    if !(1..=10).contains(&levels.len()) {
        return Err(Error::Invalid("priorities need 1–10 levels"));
    }
    if levels.iter().any(|l| !(0..=9).contains(&l.level)) {
        return Err(Error::Invalid("priority level must be 0–9"));
    }
    if levels.windows(2).any(|pair| pair[0].level == pair[1].level) {
        return Err(Error::Invalid("duplicate priority level"));
    }
    if levels.iter().any(|l| l.name.chars().count() > 32) {
        return Err(Error::Invalid(
            "priority name must contain at most 32 characters",
        ));
    }
    Ok(())
}
pub(super) fn edit(
    tx: &Transaction<'_>,
    ctx: &Context,
    project: &str,
    value: Value,
) -> Result<Value> {
    let input: PriorityEdit = input(value)?;
    let old = list(tx, project)?;
    cas(&old, "revision", input.expected_revision)?;
    let mut levels = input.levels;
    for level in &mut levels {
        level.name = level.name.trim().to_owned();
    }
    levels.sort_by_key(|l| l.level);
    validate(&levels)?;
    tx.execute(
        sql::PUT_PRIORITIES,
        params![
            project,
            serde_json::to_string(&levels)?,
            ctx.now,
            ctx.actor.to_string()
        ],
    )?;
    let before: Vec<Level> = serde_json::from_value(old["levels"].clone())?;
    for removed in before
        .iter()
        .filter(|old| !levels.iter().any(|l| l.level == old.level))
    {
        let epics = rows(tx, sql::PRIORITY_EPICS, params![project, removed.level])?;
        tx.execute(sql::CLEAR_PRIORITY, params![project, removed.level])?;
        for epic in epics {
            event(
                tx,
                ctx,
                "work",
                text(&epic, "id")?,
                revision(&epic)?,
                "priority_delete",
            )?;
        }
    }
    event(
        tx,
        ctx,
        "priority",
        project,
        input.expected_revision + 1,
        "edit",
    )?;
    list(tx, project)
}
pub(in crate::store) fn check(db: &Connection, project: &str, priority: Option<i64>) -> Result<()> {
    let Some(priority) = priority else {
        return Ok(());
    };
    let levels: Vec<Level> = serde_json::from_value(list(db, project)?["levels"].clone())?;
    if levels.iter().any(|l| l.level == priority) {
        return Ok(());
    }
    let known = levels
        .iter()
        .map(|l| format!("P{} {}", l.level, l.name).trim_end().to_owned())
        .collect::<Vec<_>>();
    Err(Error::Fields(format!(
        "priority must be one of this project's levels: {}",
        known.join(", ")
    )))
}
