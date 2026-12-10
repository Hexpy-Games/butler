//! Scripted parent and continuation rounds for directions to a running steward.
use serde_json::json;
use std::sync::atomic::Ordering;

/// The parent's round for a direction: one steer, or a repeat of it, then done.
pub(super) fn parent_steer(
    script: &super::Script,
    request: &str,
    round: usize,
) -> serde_json::Value {
    let second = request == super::DIRECTION_2;
    let replay = second && round > 0 && round <= 2 && script.replay_steer.load(Ordering::SeqCst);
    if round > 0 && !replay {
        return super::message("Direction delivered.");
    }
    let id = match (second, replay) {
        (false, _) => "steer",
        (true, false) => "steer-2",
        (true, true) => "steer-2-replay",
    };
    let by_work = script.steer_by_work.lock().unwrap().clone();
    let mut arguments = match by_work.filter(|_| second) {
        Some(work) => json!({"work_id":work,"instruction":request}),
        None => json!({"relation_id":*script.relation.lock().unwrap(),"instruction":request}),
    };
    if script.immediate_direction.load(Ordering::SeqCst) {
        arguments["mode"] = "steer".into();
    }
    if replay {
        script.replay_steer.store(false, Ordering::SeqCst);
    }
    super::call(id, "steer_steward", &arguments)
}

fn close(work: &str) -> serde_json::Value {
    super::call(
        "direction-close",
        "record_work_disposition",
        &json!({"work_id":work,"disposition":"completed","summary":"Direction applied","action_updates":[{"action_key":"read","status":"done"},{"action_key":"compare","status":"done"}],"remaining_actions":[],"followups":[]}),
    )
}

/// A direction's own turn plans, changes a file and closes its fresh Work. A
/// second direction's turn only closes the Work the first one left blocked.
pub(super) fn continuation_item(
    script: &super::Script,
    request: &str,
    body: &serde_json::Value,
) -> serde_json::Value {
    if request.starts_with(super::DIRECTION_2) {
        let work = script.continuation_work.lock().unwrap().clone();
        return match script.second_direction_step.fetch_add(1, Ordering::SeqCst) {
            0 => close(&work),
            _ => super::message("Second direction applied."),
        };
    }
    match script.continuation_step.fetch_add(1, Ordering::SeqCst) {
        0 => super::call(
            "direction-plan",
            "replace_work_plan",
            &super::plan(false, "direct"),
        ),
        1 => super::call("direction-review", "record_work_review", &super::review()),
        2 => super::call(
            "direction-write",
            "write_file",
            &json!({"path":"direction.html","content":"<!doctype html>\n<title>Direction</title>\n"}),
        ),
        3 => super::call(
            "direction-checkpoint",
            "record_work_checkpoint",
            &json!({"public_summary":"Applying the direction","next_step":"Compare the direction","action_updates":[{"action_key":"read","status":"done"},{"action_key":"compare","status":"active"}]}),
        ),
        4 => {
            let work = super::work_id(body);
            work.clone_into(&mut script.continuation_work.lock().unwrap());
            if script.continuation_blocked.load(Ordering::SeqCst) {
                return super::call(
                    "direction-blocked",
                    "record_work_disposition",
                    &json!({"work_id":work,"disposition":"blocked","summary":"Direction needs follow-up","action_updates":[],"remaining_actions":["compare"],"next_condition":"Owner follow-up","followups":[]}),
                );
            }
            close(&work)
        }
        _ => super::message("Direction applied."),
    }
}
