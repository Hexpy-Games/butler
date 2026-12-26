//! Online projects: Canon requests go to the space's server API, never to local rows.
//! A linked project keeps only id placeholders locally (store::online).
use super::*;
use crate::host::canon_online::CanonOnline;
use butler_canon::work_ids::{IdGenerator, IdKind};
use butler_gateway::gateway::butler_account_disabled;

pub(super) enum Route {
    Local,
    /// The project's link row (state `linked`).
    Cloud(Value),
    /// Removed or the space is gone, link row kept until the user forgets it. Reads see the emptied local
    /// project. Project-scoped writes (CreatePlan, CreateEpic, CreateTag, BacklogOrder, and writes on the project's
    /// surviving unbound spec nodes) get 409 canon_online_detached. By-id requests for wiped 과제/plans/tags never
    /// get here: project_scope finds nothing, so they go Local and get the existing 404 work_model_not_found.
    Detached,
}

/// Which side answers. Grants and progress stay local for every project. A List over all
/// projects (MCP) stays local and drops online projects from `project_ids`.
pub(super) async fn route(
    storage: &BtccStorage,
    request: &mut AppCanonRequest,
) -> Result<Route, GatewayApplicationError> {
    use AppCanonResource::{AllowGrant, DenyGrant, EpicProgress, Grants, List, RevokeGrant};
    if matches!(
        request.resource,
        Grants | AllowGrant | DenyGrant | RevokeGrant | EpicProgress
    ) {
        return Ok(Route::Local);
    }
    if request.resource == List && request.id.is_empty() {
        if let Some(ids) = request
            .input
            .as_mut()
            .and_then(|input| input.get_mut("project_ids"))
            .and_then(Value::as_array_mut)
        {
            // One link lookup by primary key per listed project (no whole-table read on a request).
            let listed = ids.clone();
            let online: Vec<bool> = storage
                .canon_read(move |db| {
                    listed
                        .iter()
                        .map(|id| {
                            Ok(
                                store::online_link_by_project(db, id.as_str().unwrap_or_default())?
                                    .is_some(),
                            )
                        })
                        .collect()
                })
                .await
                .map_err(error)?;
            let mut online = online.into_iter();
            ids.retain(|_| !online.next().unwrap_or(false));
        }
        return Ok(Route::Local);
    }
    let (resource, id) = (store_resource(request.resource), request.id.clone());
    let link = storage
        .canon_read(
            move |db| match store::api::project_scope(db, resource, &id) {
                Ok(project) => store::online_link_by_project(db, &project),
                Err(store::Error::NotFound) => Ok(None),
                Err(error) => Err(error),
            },
        )
        .await
        .map_err(error)?;
    Ok(match link {
        Some(link) if link["state"] == "linked" => Route::Cloud(link),
        Some(_) => Route::Detached,
        None => Route::Local,
    })
}

pub(super) fn writes(resource: AppCanonResource) -> bool {
    use AppCanonResource::{
        BacklogOrder, CheckCriterion, Comment, CreateEpic, CreatePlan, CreateTag, DeleteEpic,
        DeleteTag, EditEpic, EditPlan, EditPriorities, EditTag, PlanOrder, ProposeNewSpec,
        ProposeSpec,
    };
    matches!(
        resource,
        Comment
            | ProposeSpec
            | ProposeNewSpec
            | CheckCriterion
            | CreatePlan
            | EditPlan
            | CreateEpic
            | EditEpic
            | DeleteEpic
            | PlanOrder
            | BacklogOrder
            | CreateTag
            | EditTag
            | DeleteTag
            | EditPriorities
    )
}

pub(super) fn unsupported() -> GatewayApplicationError {
    GatewayApplicationError::Public {
        status: 400,
        code: "canon_online_unsupported".into(),
        message: "This Canon feature is not available for online projects yet.".into(),
        source: None,
    }
}

/// Epic fields the server does not keep yet.
fn refuse_unsupported_fields(request: &AppCanonRequest) -> Result<(), GatewayApplicationError> {
    if !matches!(
        request.resource,
        AppCanonResource::CreateEpic | AppCanonResource::EditEpic
    ) {
        return Ok(());
    }
    let has = |key: &str| {
        request
            .input
            .as_ref()
            .is_some_and(|input| input.get(key).is_some())
    };
    let message = if has("priority") {
        "Priority is not available for online projects yet. Send the request without priority."
    } else if has("branches") || has("commits") || has("prs") {
        "Git links are not available for online projects yet. Send the request without branches, commits and prs."
    } else {
        return Ok(());
    };
    Err(GatewayApplicationError::Public {
        status: 400,
        code: "canon_online_unsupported".into(),
        message: message.into(),
        source: None,
    })
}

pub(super) async fn execute(
    storage: BtccStorage,
    ledger: progress::ProjectReader,
    online: Option<Arc<CanonOnline>>,
    link: Value,
    request: AppCanonRequest,
) -> Result<Value, GatewayApplicationError> {
    let name = name(request.resource).ok_or_else(unsupported)?;
    refuse_unsupported_fields(&request)?;
    // Butler account off on this computer: linked projects are unreachable; their link rows stay.
    let online = online.ok_or_else(butler_account_disabled)?;
    guard(&storage, &request).await?;
    let envelope = envelope(name, &link, &request)?;
    let data = online.call(&link, envelope.clone()).await?;
    let delegated = request.delegate.is_some();
    let project = link["project_id"].as_str().unwrap_or_default().to_owned();
    if writes(request.resource) {
        let ctx = requests::context(request.delegate.clone());
        let origin = if delegated { "mcp" } else { "local" };
        let (input, written, project) = (envelope["input"].clone(), data.clone(), project.clone());
        let recorded = storage
            .canon_write(move |tx| {
                store::online_wrote(tx, &ctx, &project, origin, name, &input, &written)
            })
            .await;
        if let Err(error) = recorded {
            // The server already holds the write; the next reconcile repairs placeholders.
            tracing::warn!(%error, "Canon online placeholders were not updated");
        }
    } else {
        placeholders(
            &storage,
            project,
            store::OnlineIds::read(name, delegated, &data),
        )
        .await;
    }
    if delegated {
        return Ok(data);
    }
    let data = storage
        .canon_read(move |db| {
            let mut data = data;
            store::online_sessions(db, &mut data)?;
            Ok(data)
        })
        .await
        .map_err(error)?;
    progress::enrich(&storage, &ledger, data).await
}

/// Read ids without a placeholder get one: a read of the listed kinds (none when the response lists
/// no ids), and a write only when something is missing, so steady-state reads write nothing. Never deletes.
async fn placeholders(storage: &BtccStorage, project: String, seen: store::OnlineIds) {
    if seen.plans.is_empty() && seen.epics.is_empty() && seen.tags.is_empty() {
        return;
    }
    let target = project.clone();
    let missing = storage
        .canon_read(move |db| store::online_missing(db, &target, &seen))
        .await;
    let add = match missing {
        Ok(add) if !(add.plans.is_empty() && add.epics.is_empty() && add.tags.is_empty()) => add,
        Ok(_) => return,
        Err(error) => {
            tracing::warn!(%error, "Canon online placeholders could not be read");
            return;
        }
    };
    if let Err(error) = storage
        .canon_write(move |tx| store::online_ensure(tx, &project, &add))
        .await
    {
        tracing::warn!(%error, "Canon online placeholders were not inserted");
    }
}

/// Checks only this computer can make: MCP grants (per-computer trust) and the
/// running guard (BTCC state is local). Same errors as the local path.
async fn guard(
    storage: &BtccStorage,
    request: &AppCanonRequest,
) -> Result<(), GatewayApplicationError> {
    let (resource, id, input) = (request.resource, request.id.clone(), request.input.clone());
    let ctx = requests::context(request.delegate.clone());
    storage
        .canon_read(move |db| {
            requests::require(db, &ctx, resource, input.as_ref())?;
            let finishing = resource == AppCanonResource::EditEpic
                && matches!(
                    input.as_ref().and_then(|i| i["status"].as_str()),
                    Some("done" | "cancelled")
                );
            let running = if finishing {
                store::runtime::epic_running(db, &id)?
            } else if resource == AppCanonResource::DeleteEpic {
                store::runtime::epic_delete_running(db, &id)?
            } else {
                false
            };
            if running {
                return Err(store::Error::Running);
            }
            Ok(())
        })
        .await
        .map_err(error)
}

/// The server resource for an app resource; None = not offered for online projects.
fn name(resource: AppCanonResource) -> Option<&'static str> {
    use AppCanonResource::{
        Activity, AllowGrant, BacklogOrder, Canon, CheckCriterion, Comment, CreateEpic, CreatePlan,
        CreateTag, DeleteEpic, DeleteTag, DenyGrant, EditEpic, EditPlan, EditPriorities, EditTag,
        Epic, EpicProgress, Grants, List, Plan, PlanOrder, Priorities, ProposeNewSpec, ProposeSpec,
        RevokeGrant, Spec, Tags,
    };
    Some(match resource {
        Canon => "canon",
        Plan => "plan",
        Epic => "epic",
        Activity => "activity",
        List => "list",
        Tags => "tags",
        CreatePlan => "create_plan",
        EditPlan => "edit_plan",
        CreateEpic => "create_epic",
        EditEpic => "edit_epic",
        DeleteEpic => "delete_epic",
        PlanOrder => "plan_order",
        BacklogOrder => "backlog_order",
        CreateTag => "create_tag",
        EditTag => "edit_tag",
        DeleteTag => "delete_tag",
        Comment => "comment",
        Spec | ProposeSpec | ProposeNewSpec | CheckCriterion | Grants | AllowGrant | DenyGrant
        | RevokeGrant | EpicProgress | Priorities | EditPriorities => return None,
    })
}

/// At most 100 UTF-16 units, as the server's label rule counts them.
fn label(text: &str) -> String {
    let mut units = 0;
    text.chars()
        .take_while(|c| {
            units += c.len_utf16();
            units <= 100
        })
        .collect()
}

/// The call envelope (server spec §4.1). Creates get a new client id, so a retried
/// create returns the first result. Inputs keep only the keys the server accepts.
fn envelope(
    name: &'static str,
    link: &Value,
    request: &AppCanonRequest,
) -> Result<Value, GatewayApplicationError> {
    use AppCanonResource::{
        Activity, BacklogOrder, Canon, CreateEpic, CreatePlan, CreateTag, DeleteTag, Epic, List,
        Plan, Tags,
    };
    let mut envelope = json!({"resource": name, "project_id": link["project_id"], "via": "app"});
    if let Some(delegate) = &request.delegate {
        envelope["via"] = json!(label(&delegate.title));
        envelope["client"] = json!(label(&delegate.name));
    }
    let new_id = |kind: IdKind| {
        IdGenerator::global_next(kind, chrono::Utc::now().timestamp_millis())
            .map_err(GatewayApplicationError::internal_from)
    };
    let id = match request.resource {
        Canon | Tags | BacklogOrder | List => None,
        CreatePlan => Some(new_id(IdKind::Plan)?),
        CreateEpic => Some(new_id(IdKind::Work)?),
        CreateTag => Some(new_id(IdKind::Tag)?),
        _ => Some(request.id.clone()),
    };
    if let Some(id) = id {
        envelope["id"] = json!(id);
    }
    let input = request.input.clone().unwrap_or(Value::Null);
    let keep: &[&str] = match request.resource {
        List => &["plan_id", "include_done", "cursor"],
        Activity => &["before"],
        Canon | Plan | Epic | Tags | DeleteTag => &[],
        _ => {
            if input.is_object() {
                envelope["input"] = input;
            }
            return Ok(envelope);
        }
    };
    let picked: serde_json::Map<String, Value> = keep
        .iter()
        .filter_map(|key| {
            input
                .get(*key)
                .map(|value| ((*key).to_owned(), value.clone()))
        })
        .collect();
    if !picked.is_empty() {
        envelope["input"] = Value::Object(picked);
    }
    Ok(envelope)
}
