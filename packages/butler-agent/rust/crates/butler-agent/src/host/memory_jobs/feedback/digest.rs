use butler_memory::cognition::{
    CognitionResult, FeedbackStore, LessonDigest, LessonEvent, LessonFile,
};
use chrono::{Datelike, NaiveDate};

use super::stage2::append_events;

/// Marks unannounced active lessons as announced once per ISO week. True when a new digest was written.
pub(super) fn announce(store: &FeedbackStore, day: &str, now: &str) -> CognitionResult<bool> {
    let Ok(day) = NaiveDate::parse_from_str(day, "%Y-%m-%d") else {
        return Ok(false);
    };
    let iso = day.iso_week();
    let week = format!("{}-W{:02}", iso.year(), iso.week());
    if store
        .read_json::<LessonDigest>("digest.json")?
        .is_some_and(|digest| digest.week == week)
    {
        return Ok(false);
    }

    let mut digest = LessonDigest {
        v: 1,
        week,
        items: Vec::new(),
    };
    let mut changed = Vec::new();
    let mut events = Vec::new();
    for name in store.list("lessons")? {
        let rel = format!("lessons/{name}");
        let Some(mut file) = store.read_json::<LessonFile>(&rel)? else {
            continue;
        };
        let mut lessons: Vec<_> = file
            .items
            .iter_mut()
            .filter(|lesson| lesson.state == "active" && lesson.announced.is_none())
            .collect();
        if lessons.is_empty() {
            continue;
        }
        lessons.sort_by(|a, b| a.id.cmp(&b.id));
        for lesson in lessons {
            digest.items.push(lesson.action.clone());
            lesson.announced = Some(now.into());
            events.push(LessonEvent {
                v: 1,
                ts: now.into(),
                lesson: lesson.id.clone(),
                kind: "announced".into(),
                arm: lesson.arm.clone(),
                actor: "runtime".into(),
            });
        }
        changed.push((rel, file));
    }
    if digest.items.is_empty() {
        return Ok(false);
    }
    store.write_json("digest.json", &digest)?;
    for (rel, file) in changed {
        store.write_json(&rel, &file)?;
    }
    append_events(store, &now[..7], events)?;
    Ok(true)
}
