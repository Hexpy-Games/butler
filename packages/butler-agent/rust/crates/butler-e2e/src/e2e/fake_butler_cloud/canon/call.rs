//! Minimal stand-in for butler-cloud `POST /v1/canon/spaces/:id/call` (canon-call.ts):
//! only the resources canon_online_01 uses, with the server's response shapes
//! (server test 1 key lists) and its `changed` frame. PR 2 replaces it with the real Worker.
use super::*;

/// A refusal as (status, body); a small error type keeps clippy's result_large_err quiet.
type Refusal = (StatusCode, Value);
fn refusal(status: StatusCode, code: &str) -> Refusal {
    (status, json!({"error": {"code": code, "message": code}}))
}

pub(super) struct Epic {
    card: Value,
    field_rev: HashMap<String, i64>,
}

fn detail(card: &Value, project: &str) -> Value {
    let mut detail = card.clone();
    detail["project_id"] = json!(project);
    for (key, value) in [
        ("activity", json!([])),
        ("activity_before", Value::Null),
        ("specs", json!([])),
        ("proposals", json!([])),
    ] {
        detail[key] = value;
    }
    detail
}

impl Space {
    pub(super) fn call(
        &mut self,
        role: &str,
        account: &Value,
        device: &Value,
        body: &[u8],
    ) -> Response {
        let envelope: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
        let (Some(resource), Some(project)) = (
            envelope["resource"].as_str(),
            envelope["project_id"].as_str(),
        ) else {
            return failure(StatusCode::BAD_REQUEST, "invalid_request");
        };
        let id = envelope["id"].as_str().unwrap_or_default().to_owned();
        if role == "viewer" && !matches!(resource, "canon" | "tags" | "epic") {
            return failure(StatusCode::FORBIDDEN, "permission");
        }
        let (status, data) = match resource {
            "canon" => {
                let backlog: Vec<Value> = self
                    .epics
                    .values()
                    .map(|epic| {
                        let mut card = epic.card.clone();
                        card["project_id"] = json!(project);
                        card
                    })
                    .collect();
                (
                    StatusCode::OK,
                    json!({"project_id": project, "backlog_revision": self.backlog_revision, "backlog": backlog, "plans": []}),
                )
            }
            "tags" => (StatusCode::OK, json!([])),
            "epic" => match self.epics.get(&id) {
                Some(epic) => (StatusCode::OK, detail(&epic.card, project)),
                None => return failure(StatusCode::NOT_FOUND, "work_model_not_found"),
            },
            "create_epic" => match self.create(&id, &envelope, account, device) {
                Ok(card) => (StatusCode::CREATED, detail(&card, project)),
                Err((status, body)) => return (status, Json(body)).into_response(),
            },
            "edit_epic" => match self.edit(&id, &envelope["input"], account, device) {
                Ok(card) => (StatusCode::OK, detail(&card, project)),
                Err((status, body)) => return (status, Json(body)).into_response(),
            },
            _ => return failure(StatusCode::BAD_REQUEST, "canon_online_unsupported"),
        };
        (status, Json(json!({"data": data}))).into_response()
    }

    fn create(
        &mut self,
        id: &str,
        envelope: &Value,
        account: &Value,
        device: &Value,
    ) -> Result<Value, Refusal> {
        let title = envelope["input"]["title"].as_str().unwrap_or_default();
        if !id.starts_with("wk_") || title.trim().is_empty() {
            return Err(refusal(StatusCode::BAD_REQUEST, "work_model_invalid"));
        }
        let now = Utc::now().timestamp_millis();
        let card = json!({"id": id, "plan_id": null, "spec_node_id": null, "title": title,
            "description": envelope["input"]["description"].as_str().unwrap_or_default(), "kind": null,
            "canon_status": "planned", "canon_status_source": "person", "assignee": null, "plan_rank": "V",
            "origin": "dialog", "revision": 0, "created_at": now, "updated_at": now,
            "created_by": json!({"person": account["email"], "via": envelope["via"]}).to_string(),
            "home_session_id": null, "session_ids": [], "sessions": [], "tags": [], "tasks": [],
            "task_counts": {"total": 0}, "agent": null, "criteria": null});
        self.epics.insert(
            id.to_owned(),
            Epic {
                card: card.clone(),
                field_rev: HashMap::new(),
            },
        );
        self.backlog_revision += 1;
        let space = self.info["id"].clone();
        self.changed(
            &json!([{"kind": "work", "id": id, "revision": 0},
            {"kind": "backlog", "id": space, "revision": self.backlog_revision}]),
            account,
            device,
        );
        Ok(card)
    }

    /// Server §7: a stale `expected_revision` applies only when no touched field changed after it.
    fn edit(
        &mut self,
        id: &str,
        input: &Value,
        account: &Value,
        device: &Value,
    ) -> Result<Value, Refusal> {
        let Some(epic) = self.epics.get_mut(id) else {
            return Err(refusal(StatusCode::NOT_FOUND, "work_model_not_found"));
        };
        let current = epic.card["revision"].as_i64().unwrap_or(0);
        let Some(expected) = input["expected_revision"].as_i64() else {
            return Err(refusal(StatusCode::BAD_REQUEST, "work_model_invalid"));
        };
        let fields: Vec<&str> = ["title", "description"]
            .into_iter()
            .filter(|key| input.get(*key).is_some())
            .collect();
        let stale = fields
            .iter()
            .any(|key| epic.field_rev.get(*key).copied().unwrap_or(0) > expected);
        if expected > current || (expected < current && stale) {
            let body = json!({"error": {"code": "conflict", "message": "Revision changed.", "current": {"revision": current}}});
            return Err((StatusCode::CONFLICT, body));
        }
        let revision = current + 1;
        for key in &fields {
            epic.card[*key] = input[*key].clone();
            epic.field_rev.insert((*key).to_owned(), revision);
        }
        epic.card["revision"] = json!(revision);
        epic.card["updated_at"] = json!(Utc::now().timestamp_millis());
        let card = epic.card.clone();
        self.changed(
            &json!([{"kind": "work", "id": id, "revision": revision}]),
            account,
            device,
        );
        Ok(card)
    }

    /// One `changed` frame to every socket of the space (server canon-space.ts `sendChanged`).
    fn changed(&mut self, changes: &Value, account: &Value, device: &Value) {
        let frame = json!({"type": "changed", "changes": changes,
            "actor": {"account_id": account["id"], "device_id": device["id"]}});
        let frame = Message::Text(frame.to_string().into());
        self.sockets
            .retain(|(_, socket)| socket.send(frame.clone()).is_ok());
    }
}
