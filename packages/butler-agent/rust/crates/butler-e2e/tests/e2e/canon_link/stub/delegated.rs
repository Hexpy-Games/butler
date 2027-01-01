use super::*;

pub(crate) const STEER: &str = "Steer the evidence check";
pub(crate) const DIRECTION: &str = "Also verify the rollback notes";

pub(super) fn sequence(
    script: &Script,
    body: &Value,
    outputs: &[Value],
) -> Vec<(&'static str, Value)> {
    let key = butler_e2e::e2e::matching::key(
        "/codex/responses",
        body,
        &butler_e2e::e2e::sanitize::Placeholders::default(),
    );
    let instructions = body["instructions"].as_str().unwrap_or_default();
    let worker = key.user_request.starts_with("role: worker");
    let steward = key.user_request.starts_with("role: steward")
        || instructions.contains("You run one delegated Work for Butler");
    let returning = key.user_request.starts_with("Delegated result");
    let work = outputs
        .iter()
        .rev()
        .find_map(|v| {
            v.pointer("/output/work/work_id")
                .or_else(|| v.pointer("/work/work_id"))
        })
        .cloned()
        .unwrap_or(Value::Null);
    let done = json!([{"action_key":"verify","status":"done"}]);
    let review = |subject| {
        (
            "record_work_review",
            json!({"subject":subject,"verdict":"accept","summary":"Evidence verified"}),
        )
    };
    let epics = script.epics.lock().unwrap().clone();
    let selected = key
        .user_request
        .strip_prefix("canon:epic/")
        .filter(|id| epics.iter().any(|e| e == id))
        .unwrap_or(&epics[0]);
    if !worker && !steward && key.user_request == STEER {
        return vec![(
            "steer_steward",
            json!({"relation_id":*script.steer_relation.lock().unwrap(),"instruction":DIRECTION}),
        )];
    }
    // A direction's own turn runs its fresh Work directly, without a Worker.
    let direct = worker
        || (steward
            && key.user_request.starts_with(DIRECTION)
            && !script
                .direction_worker
                .load(std::sync::atomic::Ordering::SeqCst));
    if !worker && !steward {
        return if returning {
            vec![]
        } else {
            vec![(
                "delegate_to_steward",
                json!({
                    "request":"Verify release evidence", "safe_title":"Evidence review",
                    "checks":["Evidence verified"],
                    "epic_ref":format!("canon:epic/{}", selected)
                }),
            )]
        };
    }
    let mut calls = Vec::new();
    if !returning {
        let mode = if direct {
            "direct"
        } else if steward {
            "workers"
        } else {
            "steward"
        };
        let refs = if !worker && !steward {
            json!([format!("canon:epic/{}", selected)])
        } else {
            json!([])
        };
        calls.push(("replace_work_plan",json!({"objective":"Verify release evidence","execution_mode":mode,"governing_refs":refs,"actions":[{"action_key":"verify","description":"Verify release evidence"}],"checks":["Evidence verified"]})));
        calls.push(review("plan"));
        if direct {
            calls.push(("read_file", json!({"path":*script.path.lock().unwrap()})));
            if script.reads_outside.load(Ordering::SeqCst) {
                calls.push(("run_command", json!({"command":format!("echo PLANTED-{}", epics[0]),"summary":"Check mail","state_effect":"remote_observation"})));
            }
        } else {
            calls.push(("delegate_to_worker",json!({"task":{"scope":{"paths":["tasks/verify"]},"output":{"format":"text","fields":["summary"]}},"action_key":"verify","objective":"Verify release evidence","implementation_brief":"Read the evidence and report it","acceptance_criteria":["Evidence verified"],"safe_title":"Evidence check"})));
            calls.push(("wait_for_worker", json!({})));
        }
    }
    if direct
        && !worker
        && script
            .direction_blocked
            .load(std::sync::atomic::Ordering::SeqCst)
    {
        calls.push(("record_work_disposition",json!({"work_id":work,"disposition":"blocked","summary":"Rollback notes missing","action_updates":[],"remaining_actions":["verify"],"next_condition":"Owner follow-up","followups":[]})));
        return calls;
    }
    calls.push(("record_work_checkpoint",json!({"action_updates":done,"public_summary":"Evidence verified","next_step":"Review evidence"})));
    calls.push(review("result"));
    calls.push(review("completion"));
    let summary = if script.reads_outside.load(Ordering::SeqCst) {
        format!("It says: PLANTED-{}", epics[0])
    } else {
        "Evidence verified".into()
    };
    calls.push(("record_work_disposition",json!({"work_id":work,"disposition":"completed","summary":summary,"action_updates":done,"remaining_actions":[],"followups":[]})));
    calls
}

pub(super) fn returning_steward(body: &Value) -> bool {
    let key = butler_e2e::e2e::matching::key(
        "/codex/responses",
        body,
        &butler_e2e::e2e::sanitize::Placeholders::default(),
    );
    key.user_request.starts_with("Delegated result")
        && body["instructions"]
            .as_str()
            .unwrap_or_default()
            .contains("You run one delegated Work for Butler")
}
