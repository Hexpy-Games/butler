use std::collections::{HashMap, HashSet};

use serde_json::Value;
use sha2::{Digest, Sha256};

use super::{Evidence, Experiment, Lesson, LessonEvent, LessonFile};

/// The runtime reference behind a model-visible failure id.
pub struct LineRef {
    /// The source work record id.
    pub record: String,
    /// The index in the source record.
    pub line: usize,
    /// The opaque conversation id.
    pub conversation: String,
    /// The local record day.
    pub date: String,
    /// The evidence or event kind.
    pub kind: String,
    /// The associated tool call id.
    pub call_id: Option<String>,
    /// The associated user message id.
    pub message_id: Option<String>,
    /// Whether the user asked for this in future situations.
    pub from_now_on: bool,
}

/// The outcome of applying and activating lesson edits.
#[derive(Default)]
pub struct Applied {
    /// The events produced by the edits and activation.
    pub events: Vec<LessonEvent>,
    /// The number of lessons created.
    pub created: u32,
    /// The number of lessons activated.
    pub activated: u32,
    /// The number of rejected edits.
    pub skipped: u32,
}

/// Applies validated edits and activates eligible candidates.
pub fn apply_edit_list(
    file: &mut LessonFile,
    edits: &[Value],
    lines: &HashMap<String, LineRef>,
    experiment: &Experiment,
    split: bool,
    now: &str,
) -> Applied {
    let mut applied = Applied::default();
    for (index, edit) in edits.iter().enumerate() {
        let op = edit.get("op").and_then(Value::as_str);
        let result = match op {
            Some("add") => edit_add(file, edit, lines, now),
            Some("add_evidence") => edit_evidence(file, edit, lines, now),
            Some("retire") => edit_retire(file, edit, now),
            _ => Err("op_unknown"),
        };
        match result {
            Ok(events) => {
                if op == Some("add") {
                    applied.created += 1;
                }
                applied.events.extend(events);
            }
            Err(reason) => {
                applied.skipped += 1;
                butler_core::diagnostic!("[feedback] edit {index} skipped: {reason}");
            }
        }
    }
    let events = activate(file, experiment, split, now);
    applied.activated = u32::try_from(events.len()).unwrap_or(u32::MAX);
    applied.events.extend(events);
    applied
}

fn ids<'a>(
    edit: &Value,
    lines: &'a HashMap<String, LineRef>,
) -> Result<Vec<&'a LineRef>, &'static str> {
    let ids = edit
        .get("ids")
        .and_then(Value::as_array)
        .filter(|ids| !ids.is_empty())
        .ok_or("ids_missing")?;
    let ids = ids
        .iter()
        .map(|id| id.as_str().ok_or("ids_missing"))
        .collect::<Result<Vec<_>, _>>()?;
    let mut seen = HashSet::new();
    ids.into_iter()
        .filter(|id| seen.insert(*id))
        .map(|id| lines.get(id).ok_or("id_unknown"))
        .collect()
}

fn edit_add(
    file: &mut LessonFile,
    edit: &Value,
    lines: &HashMap<String, LineRef>,
    now: &str,
) -> Result<Vec<LessonEvent>, &'static str> {
    let when = edit
        .get("when")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .ok_or("text_missing")?;
    let action = edit
        .get("do")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .ok_or("text_missing")?;
    let example = edit
        .get("example")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .ok_or("text_missing")?;
    let refs = ids(edit, lines)?;
    let from_now_on = edit
        .get("from_now_on")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if from_now_on && !refs.iter().any(|line| line.from_now_on) {
        return Err("from_now_on_unsupported");
    }
    let digest = Sha256::digest(format!("{}\0{when}\0{action}", file.scope).as_bytes());
    let hex: String = digest
        .iter()
        .take(6)
        .map(|byte| format!("{byte:02x}"))
        .collect::<Vec<_>>()
        .concat();
    let id = format!("l-{hex}");
    if file.items.iter().any(|item| item.id == id) {
        return Err("lesson_exists");
    }
    let mut lesson = Lesson {
        id,
        scope: file.scope.clone(),
        branch: "failure".into(),
        when: when.into(),
        action: action.into(),
        example: example.into(),
        state: "candidate".into(),
        arm: None,
        from_now_on,
        situations: 0,
        evidence: Vec::new(),
        created: now.into(),
        updated: now.into(),
        last_supported: now.into(),
        retired_reason: None,
        announced: None,
    };
    add_lines(&mut lesson, refs);
    let created = event(&lesson, now, "created", "model");
    file.items.push(lesson);
    Ok(vec![created])
}

fn edit_evidence(
    file: &mut LessonFile,
    edit: &Value,
    lines: &HashMap<String, LineRef>,
    now: &str,
) -> Result<Vec<LessonEvent>, &'static str> {
    let id = edit
        .get("lesson")
        .and_then(Value::as_str)
        .ok_or("lesson_unknown")?;
    let lesson = file
        .items
        .iter_mut()
        .find(|item| item.id == id)
        .ok_or("lesson_unknown")?;
    if lesson.state == "retired" {
        return Err("lesson_retired");
    }
    add_lines(lesson, ids(edit, lines)?);
    lesson.updated = now.into();
    lesson.last_supported = now.into();
    Ok(vec![event(lesson, now, "evidence_added", "model")])
}

fn edit_retire(
    file: &mut LessonFile,
    edit: &Value,
    now: &str,
) -> Result<Vec<LessonEvent>, &'static str> {
    let id = edit
        .get("lesson")
        .and_then(Value::as_str)
        .ok_or("lesson_unknown")?;
    let lesson = file
        .items
        .iter_mut()
        .find(|item| item.id == id)
        .ok_or("lesson_unknown")?;
    if lesson.state == "retired" {
        return Err("lesson_retired");
    }
    let reason = edit
        .get("reason")
        .and_then(Value::as_str)
        .filter(|text| !text.trim().is_empty())
        .ok_or("text_missing")?;
    lesson.state = "retired".into();
    lesson.retired_reason = Some(reason.into());
    lesson.updated = now.into();
    Ok(vec![event(lesson, now, "retired", "model")])
}

fn add_lines(lesson: &mut Lesson, refs: Vec<&LineRef>) {
    for line in refs {
        if lesson
            .evidence
            .iter()
            .any(|item| item.record == line.record && item.line == line.line)
        {
            continue;
        }
        if !lesson
            .evidence
            .iter()
            .any(|item| item.conversation == line.conversation)
        {
            lesson.situations += 1;
        }
        lesson.evidence.push(Evidence {
            record: line.record.clone(),
            line: line.line,
            call_id: line.call_id.clone(),
            message_id: line.message_id.clone(),
            kind: line.kind.clone(),
            date: line.date.clone(),
            conversation: line.conversation.clone(),
        });
    }
    let drop = lesson.evidence.len().saturating_sub(10);
    lesson.evidence.drain(..drop);
}

fn activate(
    file: &mut LessonFile,
    experiment: &Experiment,
    split: bool,
    now: &str,
) -> Vec<LessonEvent> {
    let mut events = Vec::new();
    for item in &mut file.items {
        if item.state == "candidate" && (item.situations >= 2 || item.from_now_on) {
            item.state = "active".into();
            item.arm = Some(arm_for(experiment, split, item).into());
            item.updated = now.into();
            events.push(event(item, now, "activated", "runtime"));
        }
    }
    events
}

fn arm_for(experiment: &Experiment, split: bool, item: &Lesson) -> &'static str {
    if item.from_now_on || !split {
        return "none";
    }
    let mut digest = Sha256::new();
    digest.update(experiment.seed.as_bytes());
    digest.update(item.id.as_bytes());
    if digest
        .finalize()
        .first()
        .is_some_and(|byte| byte.is_multiple_of(2))
    {
        "delivered"
    } else {
        "held"
    }
}

pub(super) fn event(lesson: &Lesson, now: &str, kind: &str, actor: &str) -> LessonEvent {
    LessonEvent {
        v: 1,
        ts: now.into(),
        lesson: lesson.id.clone(),
        kind: kind.into(),
        arm: lesson.arm.clone(),
        actor: actor.into(),
    }
}
