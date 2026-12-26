use super::*;
use butler_gateway::gateway::{APP_PERSON_ID, AppCanonDelegate, delegate_capabilities};
pub(super) fn context(delegate: Option<AppCanonDelegate>) -> store::Context {
    store::Context {
        now: chrono::Utc::now().timestamp_millis(),
        actor: delegate
            .map(|d| json!({"person":APP_PERSON_ID,"via":d.title,"client":d.name,"origin":"mcp"}))
            .unwrap_or_else(|| json!({"person":APP_PERSON_ID,"via":"app"})),
    }
}
pub(super) fn admit(
    storage: BtccStorage,
    delegate: AppCanonDelegate,
    capability: String,
) -> ApplicationFuture<Value> {
    Box::pin(async move {
        let ctx = context(Some(delegate));
        let read_ctx = ctx.clone();
        let read_capability = capability.clone();
        if let Some(result) = storage
            .canon_read(move |db| store::grants::check(db, &read_ctx, &read_capability))
            .await
            .map_err(error)?
        {
            return Ok(result);
        }
        storage
            .canon_write(move |tx| store::grants::admit(tx, &ctx, &capability))
            .await
            .map_err(error)
    })
}
pub(super) fn execute(
    storage: BtccStorage,
    ledger: progress::ProjectReader,
    online: Option<Arc<CanonOnline>>,
    mut request: AppCanonRequest,
) -> ApplicationFuture<Value> {
    Box::pin(async move {
        match super::online::route(&storage, &mut request).await? {
            super::online::Route::Cloud(link) => {
                return super::online::execute(storage, ledger, online, link, request).await;
            }
            super::online::Route::Detached if super::online::writes(request.resource) => {
                return Err(crate::host::canon_online::detached());
            }
            _ => {}
        }
        let retry = request.clone();
        let AppCanonRequest {
            resource,
            id,
            input,
            delegate,
        } = request;
        let delegated = delegate.is_some();
        let query = matches!(
            resource,
            AppCanonResource::List | AppCanonResource::Activity | AppCanonResource::Grants
        );
        let result = if input.is_some() && !query {
            let input = input.unwrap_or(Value::Null);
            let ctx = context(delegate);
            let written = storage
                .canon_write(move |tx| {
                    require(tx, &ctx, resource, Some(&input))?;
                    let value = store::write_api(tx, &ctx, store_resource(resource), &id, input)?;
                    let mut value = project(tx, resource, value, delegated)?;
                    if delegated {
                        attach_git(tx, &ctx, resource, &mut value)?;
                    }
                    Ok(value)
                })
                .await;
            match written {
                // Linked after routing (§2.9): nothing was written; route again, now to the server.
                Err(StorageError::Port {
                    code: "canon_online_unsupported",
                    ..
                }) => {
                    return execute(storage, ledger, online, retry).await;
                }
                other => other.map_err(error),
            }
        } else {
            let ctx = context(delegate);
            storage
                .canon_read(move |db| {
                    let mut value = read(db, resource, &id, input, &ctx)?;
                    if delegated {
                        attach_git(db, &ctx, resource, &mut value)?;
                    }
                    Ok(value)
                })
                .await
                .map_err(error)
        }?;
        if delegated {
            Ok(result)
        } else {
            progress::enrich(&storage, &ledger, result).await
        }
    })
}

fn project(
    db: &rusqlite::Connection,
    resource: AppCanonResource,
    value: Value,
    delegated: bool,
) -> store::Result<Value> {
    if delegated
        && matches!(
            resource,
            AppCanonResource::Epic | AppCanonResource::CreateEpic | AppCanonResource::EditEpic
        )
    {
        return Ok(serde_json::to_value(store::public::project_epic(
            &value, db,
        )?)?);
    }
    if delegated && resource == AppCanonResource::CreatePlan {
        return Ok(serde_json::to_value(serde_json::from_value::<
            store::public::Plan,
        >(value)?)?);
    }
    Ok(value)
}

pub(super) fn require(
    db: &rusqlite::Connection,
    ctx: &store::Context,
    resource: AppCanonResource,
    input: Option<&Value>,
) -> store::Result<()> {
    if ctx.actor["origin"] != "mcp" {
        return Ok(());
    }
    let capabilities = delegate_capabilities(resource, input).ok_or(store::Error::Permission)?;
    for capability in capabilities {
        store::grants::require(db, ctx, capability)?;
    }
    Ok(())
}

/// Git link names are part of a delegated answer only with their own grant.
fn attach_git(
    db: &rusqlite::Connection,
    ctx: &store::Context,
    resource: AppCanonResource,
    value: &mut Value,
) -> store::Result<()> {
    use AppCanonResource::{Canon, CreateEpic, EditEpic, Epic, List, Plan};
    if !matches!(resource, List | Canon | Plan | Epic | CreateEpic | EditEpic)
        || !store::grants::allowed(db, ctx, "canon.epic.git")?
    {
        return Ok(());
    }
    if matches!(resource, List | Canon | Plan) {
        match value["epics"].as_array_mut() {
            Some(epics) => store::git::attach(db, epics),
            None => Ok(()),
        }
    } else {
        store::git::attach(db, std::slice::from_mut(value))
    }
}

fn read(
    db: &rusqlite::Connection,
    resource: AppCanonResource,
    id: &str,
    input: Option<Value>,
    ctx: &store::Context,
) -> store::Result<Value> {
    let delegated = ctx.actor["origin"] == "mcp";
    require(db, ctx, resource, input.as_ref())?;
    if delegated && resource == AppCanonResource::Activity {
        return store::activity::mcp_page(
            db,
            id,
            input.as_ref().and_then(|i| i["before"].as_i64()),
        );
    }
    if resource == AppCanonResource::EpicProgress {
        return Ok(json!({"epic_id":id}));
    }
    if delegated && resource == AppCanonResource::Epic {
        return Ok(serde_json::to_value(store::public::epic(db, id)?)?);
    }
    if delegated && resource == AppCanonResource::Canon {
        return store::page::list(db, id, &json!({}));
    }
    if delegated && resource == AppCanonResource::Plan {
        let plan = store::read_plan(db, id)?;
        return store::page::list(
            db,
            plan["project_id"].as_str().unwrap_or_default(),
            &json!({"plan_id":id}),
        );
    }
    let mut value = store::api::read_query(
        db,
        store_resource(resource),
        id,
        &input.unwrap_or(json!({})),
    )?;
    if !delegated
        && resource == AppCanonResource::List
        && let Some(epics) = value["epics"].as_array_mut()
    {
        store::criteria::enrich(db, epics)?;
    }
    project(db, resource, value, delegated)
}
