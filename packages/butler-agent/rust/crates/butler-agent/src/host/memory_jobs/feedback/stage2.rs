use std::collections::HashMap;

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
        let lesson_rel = format!("lessons/{scope}.json");
        let (mut file, lines, failures) = spawn_blocking(move || {
            let file: LessonFile = work
                .read_json(&format!("lessons/{scope}.json"))
                .map_err(failure)?
                .unwrap_or_else(|| LessonFile {
                    scope: scope.clone(),
                    ..LessonFile::default()
                });
            let (lines, failures) = scope_lines(&work, &scope, file.through.as_deref())?;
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
            Ok(Some(response)) => response,
            Ok(None) => break,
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
        let applied = apply_edit_list(&mut file, &edits, &lines, experiment, split, now);
        file.through = lines.into_values().map(|line| line.date).max();
        let (created, activated) = (applied.created, applied.activated);
        write_lessons(store, lesson_rel, now, file, applied.events).await?;
        tally.candidates += created;
        tally.activated += activated;
    }
    Ok(code)
}

async fn write_lessons(
    store: &FeedbackStore,
    lesson_rel: String,
    now: &str,
    file: LessonFile,
    added: Vec<LessonEvent>,
) -> Result<(), HostError> {
    let store = store.clone();
    let month = now[..7].to_owned();
    spawn_blocking(move || {
        store.write_json(&lesson_rel, &file)?;
        append_events(&store, &month, added)
    })
    .await
    .map_err(failure)?
    .map_err(failure)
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
