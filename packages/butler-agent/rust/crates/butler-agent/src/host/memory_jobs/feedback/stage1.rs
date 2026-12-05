use std::{
    collections::{BTreeMap, HashSet},
    path::Path,
};

use butler_memory::cognition::{
    FeedbackStore, FixEntry, FixList, WorkCounts, WorkFailure, WorkRecord,
};
use serde_json::Value;
use sha2::{Digest, Sha256};
use tokio::task::spawn_blocking;

use crate::host::HostError;

use super::{
    DayRange,
    collect::{self, Chat},
    failure,
    model::{ModelCaller, Tally},
    prompts::{STAGE1_INSTRUCTIONS, STAGE1_TASK, reply_object, stage1_prompt},
    tools::Call,
};

pub(super) const CHATS_PER_CALL: usize = 30;

/// Stage 1 for one local day of `data_root`: work records and the fix list in `store`.
/// The nightly step passes the day that just ended; a baseline run may pass any day
/// and any data root (with `cognition_home` pointing the store elsewhere).
/// Some(code) = a scope's reply or call failed; other scopes still ran.
pub(in crate::host) async fn stage1(
    store: &FeedbackStore,
    data_root: &Path,
    day: &DayRange,
    caller: &ModelCaller<'_>,
    tally: &mut Tally,
) -> Result<Option<&'static str>, HostError> {
    let (root, range) = (
        data_root.to_owned(),
        DayRange {
            day: day.day.clone(),
            from: day.from.clone(),
            to: day.to.clone(),
        },
    );
    let chats = spawn_blocking(move || collect::chats(&root, &range))
        .await
        .map_err(failure)??;
    let mut scopes = BTreeMap::<_, Vec<_>>::new();
    for chat in &chats {
        scopes
            .entry((chat.scope != "general", chat.scope.as_str()))
            .or_default()
            .push(chat);
    }
    let fix_store = store.clone();
    let mut fix: FixList = spawn_blocking(move || fix_store.read_json("fix-list.json"))
        .await
        .map_err(failure)?
        .map_err(failure)?
        .unwrap_or_default();
    let mut code = None;
    for ((_, scope), chats) in scopes {
        if tally.calls_left == 0 {
            break;
        }
        let rel = format!("work/{scope}/{}.jsonl", &day.day[..7]);
        let (month_store, month_rel) = (store.clone(), rel.clone());
        let mut lines: Vec<WorkRecord> = spawn_blocking(move || month_store.read_lines(&month_rel))
            .await
            .map_err(failure)?
            .map_err(failure)?;
        let existing: HashSet<_> = lines.iter().map(|record| record.id.as_str()).collect();
        let chats: Vec<_> = chats
            .into_iter()
            .filter(|chat| !existing.contains(record_id(chat).as_str()))
            .collect();
        let before = lines.len();
        let fix_changed =
            scope_records(&chats, day, caller, tally, &mut lines, &mut fix, &mut code).await;
        let written = lines.len() - before;
        if written > 0 {
            let month_store = store.clone();
            spawn_blocking(move || month_store.write_lines(&rel, &lines))
                .await
                .map_err(failure)?
                .map_err(failure)?;
            if fix_changed {
                let (store, fix) = (store.clone(), fix.clone());
                spawn_blocking(move || store.write_json("fix-list.json", &fix))
                    .await
                    .map_err(failure)?
                    .map_err(failure)?;
            }
            tally.records += u32::try_from(written).unwrap_or(u32::MAX);
        }
    }
    Ok(code)
}

async fn scope_records(
    chats: &[&Chat],
    day: &DayRange,
    caller: &ModelCaller<'_>,
    tally: &mut Tally,
    lines: &mut Vec<WorkRecord>,
    fix: &mut FixList,
    code: &mut Option<&'static str>,
) -> bool {
    let mut fix_changed = false;
    for chunk in chats.chunks(CHATS_PER_CALL) {
        let response = match caller
            .ask(
                tally,
                STAGE1_TASK,
                STAGE1_INSTRUCTIONS,
                &stage1_prompt(chunk),
            )
            .await
        {
            Ok(Some(response)) => response,
            Ok(None) => break,
            Err(_) => {
                code.get_or_insert("stage1_call_failed");
                continue;
            }
        };
        let Some(reply) = reply_object(&response).filter(|reply| reply["records"].is_array())
        else {
            code.get_or_insert("stage1_reply_invalid");
            continue;
        };
        let records = records_from(chunk, &reply, day);
        for (record, chat) in records.iter().zip(chunk) {
            for line in &record.failures {
                if line.routed.is_some()
                    && let Some(call) = chat
                        .calls
                        .iter()
                        .find(|call| line.call_id.as_ref() == Some(&call.call_id))
                {
                    route(fix, call, &day.day);
                    fix_changed = true;
                }
            }
        }
        lines.extend(records);
    }
    fix_changed
}

fn records_from(chunk: &[&Chat], reply: &Value, day: &DayRange) -> Vec<WorkRecord> {
    chunk
        .iter()
        .enumerate()
        .map(|(index, chat)| {
            let entry = reply["records"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|entry| entry["bundle"].as_u64() == Some(index as u64 + 1))
                .unwrap_or(&Value::Null);
            let text = |key| {
                entry[key]
                    .as_str()
                    .map(str::trim)
                    .filter(|text| !text.is_empty())
                    .map(str::to_owned)
            };
            let failures = entry["failures"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|value| {
                    let failure = failure_from(value, chat);
                    if failure.is_none() {
                        butler_core::diagnostic!("[feedback] failure line dropped");
                    }
                    failure
                })
                .collect();
            WorkRecord {
                v: 1,
                id: record_id(chat),
                date: day.day.clone(),
                request: chat.request_id.clone(),
                conversation: chat.conversation.clone(),
                asked: text("asked"),
                how: text("how"),
                next_message: if chat.next.is_some() {
                    "present"
                } else {
                    "none"
                }
                .into(),
                next_is_correction: entry["next_is_correction"].as_bool(),
                failures,
                counts: WorkCounts {
                    rounds: chat.rounds,
                    tool_calls: chat.calls.len() as u64,
                    failed_calls: chat.calls.iter().filter(|call| !call.ok).count() as u64,
                    duration_ms: chat.duration_ms,
                },
            }
        })
        .collect()
}

fn record_id(chat: &Chat) -> String {
    let digest = Sha256::digest(chat.request_id.as_bytes());
    let hex: String = digest
        .iter()
        .take(6)
        .map(|byte| format!("{byte:02x}"))
        .collect::<Vec<_>>()
        .concat();
    format!("r-{hex}")
}

fn failure_from(value: &Value, chat: &Chat) -> Option<WorkFailure> {
    let evidence = value["evidence"].as_str()?;
    if !matches!(evidence, "U" | "R" | "M") {
        return None;
    }
    let call_id = value["call_id"].as_str();
    let call = call_id.and_then(|id| chat.calls.iter().find(|call| call.call_id == id));
    let tool_or_delivery = value["tool_or_delivery"].as_bool()?;
    Some(WorkFailure {
        did: value["did"].as_str()?.into(),
        needed: value["needed"].as_str()?.into(),
        tool_or_delivery,
        from_now_on: value["from_now_on"].as_bool()?,
        evidence: evidence.into(),
        call_id: call_id.map(str::to_owned),
        message_id: value["message_id"].as_str().map(str::to_owned),
        tool: call.map(|call| call.tool.clone()),
        code: call.and_then(|call| call.code.clone()),
        target_kind: call.and_then(|call| call.target_kind.clone()),
        routed: (tool_or_delivery && call.is_some()).then(|| "fix".into()),
    })
}

fn route(fix: &mut FixList, call: &Call, day: &str) {
    if let Some(entry) = fix
        .items
        .iter_mut()
        .find(|entry| entry.tool == call.tool && entry.code == call.code)
    {
        entry.count += 1;
        entry.last = day.into();
    } else {
        fix.items.push(FixEntry {
            tool: call.tool.clone(),
            code: call.code.clone(),
            count: 1,
            first: day.into(),
            last: day.into(),
            status: "open".into(),
        });
    }
}
