use serde_json::{Map, Value, json};

use crate::cognition::CognitionResult;

use super::{FeedbackStore, LessonEvent, LessonFile, apply::event};

/// Retires the lesson `id` for the owner. The error is a fixed code.
pub fn owner_delete(
    file: &mut LessonFile,
    id: &str,
    now: &str,
) -> Result<LessonEvent, &'static str> {
    let lesson = file
        .items
        .iter_mut()
        .find(|item| item.id == id)
        .filter(|item| item.arm.is_some())
        .ok_or("lesson_unknown")?;
    if lesson.state != "active" {
        return Err("lesson_state");
    }
    lesson.state = "retired".into();
    lesson.retired_reason = Some("owner".into());
    lesson.updated = now.into();
    Ok(event(lesson, now, "retired", "owner"))
}

/// The lessons the owner can see, as JSON rows.
pub fn owner_view(store: &FeedbackStore) -> CognitionResult<Vec<Value>> {
    let mut lessons = Vec::new();
    for name in store.list("lessons")? {
        if let Some(file) = store.read_json::<LessonFile>(&format!("lessons/{name}"))? {
            lessons.extend(
                file.items
                    .into_iter()
                    .filter(|lesson| lesson.arm.is_some() && lesson.state == "active"),
            );
        }
    }
    lessons.sort_by(|a, b| {
        (a.scope != "general")
            .cmp(&(b.scope != "general"))
            .then_with(|| a.scope.cmp(&b.scope))
            .then_with(|| b.created.cmp(&a.created))
            .then_with(|| a.id.cmp(&b.id))
    });
    Ok(lessons
        .into_iter()
        .map(|lesson| {
            json!({
                "id": lesson.id, "scope": lesson.scope, "when": lesson.when,
                "do": lesson.action, "example": lesson.example,
            })
        })
        .collect())
}

/// Everything in the feedback folder, opened, for analysis outside Butler.
pub fn owner_export(store: &FeedbackStore) -> CognitionResult<Value> {
    let mut lessons = Vec::new();
    for name in store.list("lessons")? {
        lessons.extend(store.read_json::<Value>(&format!("lessons/{name}"))?);
    }
    let mut events = Vec::new();
    for name in store.list("events")? {
        if name.ends_with(".jsonl") {
            events.extend(store.read_lines::<Value>(&format!("events/{name}"))?);
        }
    }
    let mut work = Map::new();
    for scope in store.list("work")? {
        let dir = format!("work/{scope}");
        let mut records = Vec::new();
        for name in store.list(&dir)? {
            if name.ends_with(".jsonl") {
                records.extend(store.read_lines::<Value>(&format!("{dir}/{name}"))?);
            }
        }
        work.insert(scope, Value::Array(records));
    }
    Ok(json!({
        "v": 1, "lessons": lessons, "events": events, "work": work,
        "counts": store.read_json::<Value>("counts.json")?,
        "fix_list": store.read_json::<Value>("fix-list.json")?,
        "experiment": store.read_json::<Value>("experiment.json")?,
        "digest": store.read_json::<Value>("digest.json")?,
    }))
}
