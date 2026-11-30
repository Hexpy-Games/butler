//! Stand-in for butler-cloud `POST /v1/canon/spaces/:id/call` (apps/api/src/canon-store.ts at
//! f823849): only the resources the canon_online E2E uses, with the server's response key sets
//! (checked against fixtures/canon-call-keys.json) and its `changed` frames.
//! Not modelled: ranks (cards keep list order; `plan_rank` is a constant), creating into a plan
//! bumps only the plan, tags, comments, activity, limits, MCP projections, idempotent replay.
//! The tests choose this backend in one place (tests/e2e/canon_online/cloud.rs).
use super::*;

/// A refusal as (status, body); a small error type keeps clippy's result_large_err quiet.
type Refusal = (StatusCode, Value);
fn refusal(status: StatusCode, code: &str) -> Refusal {
    (status, json!({"error": {"code": code, "message": code}}))
}
fn conflict(revision: i64) -> Refusal {
    let error = json!({"code": "conflict", "message": "Revision changed.", "current": {"revision": revision}});
    (StatusCode::CONFLICT, json!({ "error": error }))
}
fn missing() -> Refusal {
    refusal(StatusCode::NOT_FOUND, "work_model_not_found")
}

/// A plan or 과제 row and its per-field revisions (server §7).
pub(super) struct Entity {
    row: Value,
    field_rev: HashMap<String, i64>,
}
impl Entity {
    fn new(row: Value) -> Self {
        Self {
            row,
            field_rev: HashMap::new(),
        }
    }
    fn revision(&self) -> i64 {
        self.row["revision"].as_i64().unwrap_or(0)
    }
    /// Server `checkRevision`: a stale revision applies only when no touched field changed after it.
    fn check(&self, expected: &Value, keys: &[&str]) -> Result<(), Refusal> {
        let Some(expected) = expected.as_i64() else {
            return Err(refusal(StatusCode::BAD_REQUEST, "work_model_invalid"));
        };
        let current = self.revision();
        let stale = keys
            .iter()
            .any(|key| self.field_rev.get(*key).copied().unwrap_or(0) > expected);
        if expected > current || (expected < current && stale) {
            return Err(conflict(current));
        }
        Ok(())
    }
    /// Server `bumped`: one revision per write; the touched fields remember it.
    fn bump(&mut self, keys: &[&str]) -> i64 {
        let revision = self.revision() + 1;
        for key in keys {
            self.field_rev.insert((*key).to_owned(), revision);
        }
        self.row["revision"] = json!(revision);
        self.row["updated_at"] = json!(Utc::now().timestamp_millis());
        revision
    }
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
        let input = &envelope["input"];
        if role == "viewer" && !matches!(resource, "canon" | "tags" | "epic") {
            return failure(StatusCode::FORBIDDEN, "permission");
        }
        let mut changes = Vec::new();
        let result = match resource {
            "canon" => Ok((StatusCode::OK, self.overview(project))),
            "tags" => Ok((StatusCode::OK, json!([]))),
            "epic" => self.epic(&id, project).map(|data| (StatusCode::OK, data)),
            "create_plan" => self
                .create_plan(&id, &envelope, account, &mut changes)
                .map(|()| (StatusCode::CREATED, self.plan_detail(&id, project))),
            "create_epic" => self
                .create_epic(&id, &envelope, account, &mut changes)
                .and_then(|()| self.epic(&id, project))
                .map(|data| (StatusCode::CREATED, data)),
            "edit_epic" => self
                .edit_epic(&id, input, &mut changes)
                .and_then(|()| self.epic(&id, project))
                .map(|data| (StatusCode::OK, data)),
            "delete_epic" => self.delete_epic(&id, input, &mut changes).map(|title| {
                (
                    StatusCode::OK,
                    json!({"id": id, "title": title, "deleted": true}),
                )
            }),
            "plan_order" => self
                .order(&id, input, &mut changes)
                .map(|()| (StatusCode::OK, self.plan_detail(&id, project))),
            _ => Err(refusal(StatusCode::BAD_REQUEST, "canon_online_unsupported")),
        };
        match result {
            Ok((status, data)) => {
                if !changes.is_empty() {
                    self.changed(&changes, account, device);
                }
                (status, Json(json!({ "data": data }))).into_response()
            }
            Err((status, body)) => (status, Json(body)).into_response(),
        }
    }

    // ---- views (server §6)

    fn card(&self, id: &str, project: &str) -> Value {
        let mut card = self.epics[id].row.clone();
        card["project_id"] = json!(project);
        card
    }
    fn cards(&self, list: &str, project: &str) -> Vec<Value> {
        self.lists
            .get(list)
            .into_iter()
            .flatten()
            .map(|id| self.card(id, project))
            .collect()
    }
    fn overview(&self, project: &str) -> Value {
        let plans: Vec<Value> = self
            .plans
            .iter()
            .map(|(id, plan)| {
                let mut row = plan.row.clone();
                row["project_id"] = json!(project);
                row["works"] = json!(self.cards(id, project));
                row
            })
            .collect();
        json!({"project_id": project, "backlog_revision": self.backlog_revision,
            "backlog": self.cards("", project), "plans": plans})
    }
    fn plan_detail(&self, id: &str, project: &str) -> Value {
        let works = self.cards(id, project);
        let done = works
            .iter()
            .filter(|work| work["canon_status"] == "done")
            .count();
        let mut row = self.plans[id].row.clone();
        row["project_id"] = json!(project);
        row["progress"] = json!({"total": works.len(), "done": done});
        row["works"] = json!(works);
        row
    }
    fn epic(&self, id: &str, project: &str) -> Result<Value, Refusal> {
        if !self.epics.contains_key(id) {
            return Err(missing());
        }
        let mut detail = self.card(id, project);
        for (key, value) in [
            ("activity", json!([])),
            ("activity_before", Value::Null),
            ("specs", json!([])),
            ("proposals", json!([])),
        ] {
            detail[key] = value;
        }
        Ok(detail)
    }

    // ---- writes (server §7–§10)

    /// Server `bump`: a plan's revision (field `order`) or the backlog's, recorded as a change.
    fn bump(&mut self, list: &str, changes: &mut Vec<Value>) {
        if list.is_empty() {
            self.backlog_revision += 1;
            changes.push(json!({"kind": "backlog", "id": self.info["id"], "revision": self.backlog_revision}));
        } else if let Some(plan) = self.plans.get_mut(list) {
            let revision = plan.bump(&["order"]);
            changes.push(json!({"kind": "plan", "id": list, "revision": revision}));
        }
    }
    fn create_plan(
        &mut self,
        id: &str,
        envelope: &Value,
        account: &Value,
        changes: &mut Vec<Value>,
    ) -> Result<(), Refusal> {
        let input = &envelope["input"];
        let title = input["title"].as_str().unwrap_or_default();
        if !id.starts_with("pl_") || title.trim().is_empty() {
            return Err(refusal(StatusCode::BAD_REQUEST, "work_model_invalid"));
        }
        let now = Utc::now().timestamp_millis();
        let row = json!({"id": id, "title": title, "description": input["description"].as_str().unwrap_or_default(),
            "due_on": input["due_on"].clone(), "status": "open", "revision": 0, "created_at": now, "updated_at": now,
            "created_by": json!({"person": account["email"], "via": envelope["via"]}).to_string()});
        self.plans.insert(id.to_owned(), Entity::new(row));
        self.lists.insert(id.to_owned(), Vec::new());
        changes.push(json!({"kind": "plan", "id": id, "revision": 0}));
        Ok(())
    }
    fn create_epic(
        &mut self,
        id: &str,
        envelope: &Value,
        account: &Value,
        changes: &mut Vec<Value>,
    ) -> Result<(), Refusal> {
        let input = &envelope["input"];
        let title = input["title"].as_str().unwrap_or_default();
        if !id.starts_with("wk_") || title.trim().is_empty() {
            return Err(refusal(StatusCode::BAD_REQUEST, "work_model_invalid"));
        }
        let list = input["plan_id"].as_str().unwrap_or_default().to_owned();
        if !list.is_empty() && !self.plans.contains_key(&list) {
            return Err(missing());
        }
        let now = Utc::now().timestamp_millis();
        let row = json!({"id": id, "plan_id": input["plan_id"].clone(), "spec_node_id": null, "title": title,
            "description": input["description"].as_str().unwrap_or_default(), "kind": null,
            "canon_status": "planned", "canon_status_source": "person", "assignee": null, "plan_rank": "V",
            "origin": "dialog", "revision": 0, "created_at": now, "updated_at": now,
            "created_by": json!({"person": account["email"], "via": envelope["via"]}).to_string(),
            "home_session_id": null, "session_ids": [], "sessions": [], "tags": [], "tasks": [],
            "task_counts": {"total": 0}, "agent": null, "criteria": null});
        self.epics.insert(id.to_owned(), Entity::new(row));
        self.lists
            .entry(list.clone())
            .or_default()
            .push(id.to_owned());
        changes.push(json!({"kind": "work", "id": id, "revision": 0}));
        self.bump(&list, changes);
        Ok(())
    }
    fn edit_epic(
        &mut self,
        id: &str,
        input: &Value,
        changes: &mut Vec<Value>,
    ) -> Result<(), Refusal> {
        let moving = input.get("plan_id").is_some() || input.get("before_id").is_some();
        let fields: Vec<&str> = ["title", "description"]
            .into_iter()
            .filter(|key| input.get(*key).is_some())
            .collect();
        let mut keys = fields.clone();
        if moving {
            keys.push("position");
        }
        let epic = self.epics.get(id).ok_or_else(missing)?;
        epic.check(&input["expected_revision"], &keys)?;
        let old = epic.row["plan_id"].as_str().unwrap_or_default().to_owned();
        if moving {
            self.place(id, &old, input, changes)?;
        }
        let epic = self.epics.get_mut(id).ok_or_else(missing)?;
        for key in &fields {
            epic.row[*key] = input[*key].clone();
        }
        let revision = epic.bump(&keys);
        changes.insert(0, json!({"kind": "work", "id": id, "revision": revision}));
        Ok(())
    }
    /// Server `position`: into `plan_id` (or the current container) before `before_id`, else last.
    fn place(
        &mut self,
        id: &str,
        old: &str,
        input: &Value,
        changes: &mut Vec<Value>,
    ) -> Result<(), Refusal> {
        let dest = match input.get("plan_id") {
            Some(plan) => plan.as_str().unwrap_or_default().to_owned(),
            None => old.to_owned(),
        };
        if !dest.is_empty() && !self.plans.contains_key(&dest) {
            return Err(missing());
        }
        let mut works = self.lists.get(&dest).cloned().unwrap_or_default();
        works.retain(|work| work != id);
        let index = match input["before_id"].as_str() {
            Some(before) => works
                .iter()
                .position(|work| work == before)
                .ok_or_else(|| refusal(StatusCode::BAD_REQUEST, "work_model_invalid"))?,
            None => works.len(),
        };
        works.insert(index, id.to_owned());
        if let Some(list) = self.lists.get_mut(old) {
            list.retain(|work| work != id);
        }
        self.lists.insert(dest.clone(), works);
        if let Some(epic) = self.epics.get_mut(id) {
            epic.row["plan_id"] = if dest.is_empty() {
                Value::Null
            } else {
                json!(dest)
            };
        }
        if dest != old {
            self.bump(old, changes);
        }
        self.bump(&dest, changes);
        Ok(())
    }
    /// Server `deleteEpic`: strict revision; the container is bumped. Returns the title.
    fn delete_epic(
        &mut self,
        id: &str,
        input: &Value,
        changes: &mut Vec<Value>,
    ) -> Result<Value, Refusal> {
        let epic = self.epics.get(id).ok_or_else(missing)?;
        let revision = epic.revision();
        if input["expected_revision"].as_i64() != Some(revision) {
            return Err(conflict(revision));
        }
        let list = epic.row["plan_id"].as_str().unwrap_or_default().to_owned();
        let title = epic.row["title"].clone();
        self.epics.remove(id);
        if let Some(works) = self.lists.get_mut(&list) {
            works.retain(|work| work != id);
        }
        changes.push(json!({"kind": "work", "id": id, "revision": revision, "deleted": true}));
        self.bump(&list, changes);
        Ok(title)
    }
    /// Server `order` for a plan: field rule on `order`; `work_ids` must be the plan's cards exactly once.
    fn order(&mut self, id: &str, input: &Value, changes: &mut Vec<Value>) -> Result<(), Refusal> {
        let plan = self.plans.get(id).ok_or_else(missing)?;
        plan.check(&input["expected_revision"], &["order"])?;
        let wanted: Vec<String> = input["work_ids"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|w| w.as_str().map(str::to_owned))
            .collect();
        let mut given = wanted.clone();
        given.sort();
        given.dedup();
        let mut current = self.lists.get(id).cloned().unwrap_or_default();
        current.sort();
        if given != current || given.len() != wanted.len() {
            return Err(refusal(StatusCode::BAD_REQUEST, "work_model_invalid"));
        }
        self.bump(id, changes);
        for work in &wanted {
            if let Some(epic) = self.epics.get_mut(work) {
                let revision = epic.bump(&["position"]);
                changes.push(json!({"kind": "work", "id": work, "revision": revision}));
            }
        }
        self.lists.insert(id.to_owned(), wanted);
        Ok(())
    }

    /// One `changed` frame to every socket of the space (server canon-space.ts `sendChanged`).
    fn changed(&mut self, changes: &[Value], account: &Value, device: &Value) {
        let frame = json!({"type": "changed", "changes": changes,
            "actor": {"account_id": account["id"], "device_id": device["id"]}});
        let frame = Message::Text(frame.to_string().into());
        self.sockets
            .retain(|(_, socket)| socket.send(frame.clone()).is_ok());
    }
}
