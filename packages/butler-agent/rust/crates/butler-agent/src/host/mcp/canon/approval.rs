use super::*;
use rmcp::model::{ElicitRequestParams, ElicitationAction, ElicitationSchema};

#[derive(serde::Serialize)]
pub(super) struct Outcome {
    proposal_id: Value,
    spec_id: Value,
    epic_id: Value,
    summary: Value,
    outcome: &'static str,
    revision: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    next: Option<&'static str>,
}

pub(super) fn outcome(row: &Value) -> Outcome {
    Outcome {
        proposal_id: row["id"].clone(),
        spec_id: row["spec_id"].clone(),
        epic_id: row["epic_id"].clone(),
        summary: row["summary"].clone(),
        outcome: match row["state"].as_str() {
            Some("applied") => "applied",
            Some("cancelled") => "declined",
            Some("superseded") => "superseded",
            Some("stale") => "stale",
            _ => "awaiting_approval",
        },
        revision: row["revision"].clone(),
        next: None,
    }
}

pub(super) async fn settle(
    client: &Client,
    context: &RequestContext<RoleServer>,
    created: Value,
) -> Result<Outcome, Error> {
    let mut outcome = outcome(&created);
    if created["awaits_app"] == true {
        outcome.next = Some(
            "The user has to approve this in the Butler app: open the epic on the project's canon board. Read the result with canon_get_proposal. Do not propose it again.",
        );
        return Ok(outcome);
    }
    if created["state"] == "applied" {
        return Ok(outcome);
    }
    let message = message(&created);
    let requested_schema = ElicitationSchema::builder()
        .build()
        .map_err(|error| Error::new("invalid_arguments", error))?;
    let accepted = context
        .peer
        .create_elicitation(ElicitRequestParams::FormElicitationParams {
            meta: None,
            message,
            requested_schema,
        })
        .await
        .is_ok_and(|reply| reply.action == ElicitationAction::Accept);
    let id = created["id"].as_str().unwrap_or_default();
    let reply = client
        .request(
            reqwest::Method::POST,
            &format!("/canon/proposals/{}", component(id)),
            Some(json!({"outcome":if accepted {"accepted"} else {"declined"}})),
        )
        .await?;
    match (reply["ok"].as_bool(), reply["state"].as_str()) {
        (Some(true), Some("applied")) => {
            outcome.outcome = "applied";
            outcome.spec_id = reply["applied"][0]["id"].clone();
            outcome.revision = reply["applied"][0]["revision"].clone();
        }
        (Some(true), Some("cancelled")) => outcome.outcome = "declined",
        _ => {
            return Err(Error::new(
                reply["error"]["code"].as_str().unwrap_or("permission"),
                reply["error"]["message"].as_str().unwrap_or_default(),
            ));
        }
    }
    Ok(outcome)
}

fn message(created: &Value) -> String {
    let approval = &created["approval"];
    let title = approval["spec_title"].as_str().unwrap_or_default();
    let action = if approval["op"] == "spec.create" {
        "추가를"
    } else {
        "변경을"
    };
    let mut lines = vec![format!("\"{title}\" 명세 {action} 반영할까요?")];
    if let Some(status) = match approval["epic_status"].as_str() {
        Some("done") => Some("완료"),
        Some("cancelled") => Some("취소됨"),
        _ => None,
    } {
        lines.push(format!("과제 상태: {status}"));
    }
    for (key, label) in [("removed", "삭제되는 기준"), ("changed", "바뀌는 기준")] {
        let ids: Vec<_> = approval[key]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        if !ids.is_empty() {
            lines.push(format!("{label}: {}", ids.join(", ")));
        }
    }
    let summary = created["summary"].as_str().unwrap_or_default();
    lines.push(format!("요약: {summary}"));
    lines.join("\n")
}
