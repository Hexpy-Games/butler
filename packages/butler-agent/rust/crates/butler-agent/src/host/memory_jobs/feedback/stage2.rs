use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex},
};

use butler_memory::cognition::{
    CognitionResult, Experiment, FeedbackStore, LessonEvent, LessonFile, LineRef, WorkRecord,
    apply_edit_list, scope_key,
};
use serde_json::{Value, json};
use tokio::task::spawn_blocking;

use crate::host::{DateParser, HostError};

use super::{
    failure,
    model::{ModelCaller, Tally},
    prompts::{STAGE2_INSTRUCTIONS, STAGE2_TASK, reply_object, stage2_prompt},
};

pub(super) const MIN_LINES: usize = 20;
pub(super) const RETENTION_DAYS: i64 = 180;

pub(in crate::host) async fn stage2(
    store: &FeedbackStore,
    experiment: &Experiment,
    split: bool,
    now: &str,
    caller: &ModelCaller<'_>,
    tally: &mut Tally,
    lock: &Arc<Mutex<()>>,
) -> Result<Option<&'static str>, HostError> {
    let work = store.clone();
    let scopes = spawn_blocking(move || work.list("work"))
        .await
        .map_err(failure)?
        .map_err(failure)?;
    let mut code = None;
    for scope in scopes
        .into_iter()
        .filter(|scope| scope_key(Some(scope)).is_some())
    {
        if tally.calls_left == 0 {
            break;
        }
        let work = store.clone();
        let work_scope = scope.clone();
        let (file, lines, failures) = spawn_blocking(move || {
            let file: LessonFile = work
                .read_json(&format!("lessons/{work_scope}.json"))
                .map_err(failure)?
                .unwrap_or_else(|| LessonFile {
                    scope: work_scope.clone(),
                    ..LessonFile::default()
                });
            let (lines, failures) = scope_lines(&work, &work_scope, file.through.as_deref())?;
            Ok::<_, HostError>((file, lines, failures))
        })
        .await
        .map_err(failure)??;
        if lines.len() < MIN_LINES {
            continue;
        }
        let lessons: Vec<_> = file
            .items
            .iter()
            .map(|item| {
                json!({
                    "id": item.id, "when": item.when, "do": item.action, "state": item.state,
                })
            })
            .collect();
        let response = match caller
            .ask(
                tally,
                STAGE2_TASK,
                STAGE2_INSTRUCTIONS,
                &stage2_prompt(&failures, &lessons),
            )
            .await
        {
            // A reply that a deletion overtook is not applied.
            Ok(Some(response)) if !caller.cancellation.is_cancelled() => response,
            Ok(_) => break,
            Err(_) => {
                code.get_or_insert("stage2_call_failed");
                continue;
            }
        };
        let Some(Value::Array(edits)) =
            reply_object(&response).map(|mut reply| reply["edits"].take())
        else {
            code.get_or_insert("stage2_reply_invalid");
            continue;
        };
        let (created, activated) =
            apply_lessons(store, lock, scope, edits, lines, (experiment, split), now).await?;
        tally.candidates += created;
        tally.activated += activated;
    }
    Ok(code)
}

async fn apply_lessons(
    store: &FeedbackStore,
    lock: &Arc<Mutex<()>>,
    scope: String,
    edits: Vec<Value>,
    lines: HashMap<String, LineRef>,
    (experiment, split): (&Experiment, bool),
    now: &str,
) -> Result<(u32, u32), HostError> {
    let store = store.clone();
    let lock = lock.clone();
    let experiment = experiment.clone();
    let now = now.to_owned();
    let through = lines.values().map(|line| &line.date).max().cloned();
    spawn_blocking(move || {
        let _guard = lock.lock().map_err(|_| "feedback_lock_failed")?;
        // A purge may have removed records during the model call.
        let present = record_ids(&store, &scope)?;
        let mut lines = lines;
        lines.retain(|_, line| present.contains(&line.record));
        let lesson_rel = format!("lessons/{scope}.json");
        let mut file = store
            .read_json(&lesson_rel)
            .map_err(failure)?
            .unwrap_or_else(|| LessonFile {
                scope,
                ..LessonFile::default()
            });
        let applied = apply_edit_list(&mut file, &edits, &lines, &experiment, split, &now);
        file.through = through;
        store.write_json(&lesson_rel, &file).map_err(failure)?;
        append_events(&store, &now[..7], applied.events).map_err(failure)?;
        Ok((applied.created, applied.activated))
    })
    .await
    .map_err(failure)?
}

fn record_ids(store: &FeedbackStore, scope: &str) -> Result<HashSet<String>, HostError> {
    let dir = format!("work/{scope}");
    let mut ids = HashSet::new();
    for month in store.list(&dir).map_err(failure)? {
        if month.ends_with(".jsonl") {
            let records: Vec<WorkRecord> = store
                .read_lines(&format!("{dir}/{month}"))
                .map_err(failure)?;
            ids.extend(records.into_iter().map(|record| record.id));
        }
    }
    Ok(ids)
}

pub(super) fn append_events(
    store: &FeedbackStore,
    month: &str,
    added: Vec<LessonEvent>,
) -> CognitionResult<()> {
    let events_rel = format!("events/{month}.jsonl");
    let mut events: Vec<LessonEvent> = store.read_lines(&events_rel)?;
    events.extend(added);
    store.write_lines(&events_rel, &events)
}

fn scope_lines(
    store: &FeedbackStore,
    scope: &str,
    through: Option<&str>,
) -> Result<(HashMap<String, LineRef>, Vec<Value>), HostError> {
    let dir = format!("work/{scope}");
    let mut lines = HashMap::new();
    let mut prompt = Vec::new();
    for month in store.list(&dir).map_err(failure)? {
        let Some(stem) = month.strip_suffix(".jsonl") else {
            continue;
        };
        if through.is_some_and(|through| stem < through.get(..7).unwrap_or(through)) {
            continue;
        }
        let records: Vec<WorkRecord> = store
            .read_lines(&format!("{dir}/{month}"))
            .map_err(failure)?;
        for record in records
            .into_iter()
            .filter(|record| through.is_none_or(|through| record.date.as_str() > through))
        {
            for (index, failure) in record.failures.into_iter().enumerate() {
                if failure.routed.is_some() {
                    continue;
                }
                let id = format!("{}/{index}", record.id);
                prompt.push(json!({
                    "id": id, "conversation": record.conversation, "did": failure.did,
                    "needed": failure.needed, "tool_or_delivery": failure.tool_or_delivery,
                    "from_now_on": failure.from_now_on, "evidence": failure.evidence,
                }));
                lines.insert(
                    id,
                    LineRef {
                        record: record.id.clone(),
                        line: index,
                        conversation: record.conversation.clone(),
                        date: record.date.clone(),
                        kind: failure.evidence,
                        call_id: failure.call_id,
                        message_id: failure.message_id,
                        from_now_on: failure.from_now_on,
                    },
                );
            }
        }
    }
    Ok((lines, prompt))
}

pub(super) fn prune_work(
    store: &FeedbackStore,
    parser: &DateParser,
    started_ms: i64,
) -> Result<(), HostError> {
    let (cutoff, _) = parser
        .local_day_and_minute(started_ms - RETENTION_DAYS * 86_400_000)
        .map_err(failure)?;
    let cutoff = &cutoff[..7];
    for scope in store.list("work").map_err(failure)? {
        if scope_key(Some(&scope)).is_none() {
            continue;
        }
        let dir = format!("work/{scope}");
        for month in store.list(&dir).map_err(failure)? {
            if let Some(stem) = month.strip_suffix(".jsonl")
                && stem < cutoff
            {
                store.remove(&format!("{dir}/{month}")).map_err(failure)?;
            }
        }
    }
    Ok(())
}
