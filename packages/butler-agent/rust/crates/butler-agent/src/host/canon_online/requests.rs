//! `/setup/canon-online` actions. Each request reads the signed-in identity
//! once and passes its token to every cloud call it makes.
use super::*;
use reqwest::Method;

use crate::host::app::canon::error as storage_error;
use crate::host::app::runtime_ports::{CloudIdentity, signed_out};

fn public(status: u16, code: &str, message: &str) -> GatewayApplicationError {
    GatewayApplicationError::Public {
        status,
        code: code.into(),
        message: message.into(),
        source: None,
    }
}
fn not_linked() -> GatewayApplicationError {
    public(
        404,
        "canon_online_not_linked",
        "This project is not online.",
    )
}
fn already_linked() -> GatewayApplicationError {
    public(
        409,
        "canon_online_linked",
        "This project is already online.",
    )
}
fn not_empty(message: &str) -> GatewayApplicationError {
    public(409, "canon_online_project_not_empty", message)
}
fn now() -> i64 {
    chrono::Utc::now().timestamp_millis()
}
/// Accepts `expected` or 404 (already gone on the server).
fn gone_ok(result: Result<Value, GatewayApplicationError>) -> Result<(), GatewayApplicationError> {
    match result {
        Ok(_) | Err(GatewayApplicationError::Public { status: 404, .. }) => Ok(()),
        Err(error) => Err(error),
    }
}

pub(super) async fn handle(
    online: &CanonOnline,
    request: CanonOnlineRequest,
) -> Result<Value, GatewayApplicationError> {
    if let CanonOnlineRequest::Status = request {
        let links = online
            .storage
            .canon_read(store::online_links)
            .await
            .map_err(storage_error)?;
        let links: Vec<Value> = links.iter().map(|link| online.view(link)).collect();
        return Ok(json!({"links": links}));
    }
    if let CanonOnlineRequest::Unlink { project_id } = request {
        return unlink(online, project_id).await;
    }
    let id = online.account.identity().await?.ok_or_else(signed_out)?;
    let account = &online.account;
    match request {
        CanonOnlineRequest::Spaces => {
            let mut value = account
                .canon(&id.token, Method::GET, "/spaces", None, 200)
                .await?;
            let links = online
                .storage
                .canon_read(store::online_links)
                .await
                .map_err(storage_error)?;
            for space in value["spaces"].as_array_mut().into_iter().flatten() {
                let link = links.iter().find(|link| link["space_id"] == space["id"]);
                space["project_id"] = link.map_or(Value::Null, |link| link["project_id"].clone());
            }
            Ok(value)
        }
        CanonOnlineRequest::Link { project_id, name } => link(online, &id, project_id, name).await,
        CanonOnlineRequest::Join { project_id, token } => {
            join(online, &id, project_id, token).await
        }
        CanonOnlineRequest::Leave { project_id } => {
            let link = link_row(online, &project_id)
                .await?
                .ok_or_else(not_linked)?;
            same_account(&link, &id)?;
            let space = link["space_id"].as_str().unwrap_or_default();
            let member = format!("{}/members/{}", path(space), encode(&id.account_id));
            gone_ok(
                account
                    .canon(&id.token, Method::DELETE, &member, None, 204)
                    .await,
            )?;
            forget(online, project_id).await?;
            Ok(json!({"left": true}))
        }
        request => member_request(online, &id.token, request).await,
    }
}

/// Members, invites and roles: passthrough calls on a linked project's space.
async fn member_request(
    online: &CanonOnline,
    token: &str,
    request: CanonOnlineRequest,
) -> Result<Value, GatewayApplicationError> {
    let account = &online.account;
    match request {
        CanonOnlineRequest::Members { project_id } => {
            let space = path(&linked(online, &project_id).await?);
            account
                .canon(token, Method::GET, &format!("{space}/members"), None, 200)
                .await
        }
        CanonOnlineRequest::Invite {
            project_id,
            email,
            role,
        } => {
            let space = path(&linked(online, &project_id).await?);
            let body = json!({"email": email, "role": role});
            account
                .canon(
                    token,
                    Method::POST,
                    &format!("{space}/invites"),
                    Some(body),
                    201,
                )
                .await
        }
        CanonOnlineRequest::RevokeInvite {
            project_id,
            invite_id,
        } => {
            let space = path(&linked(online, &project_id).await?);
            let invite = format!("{space}/invites/{}", encode(&invite_id));
            account
                .canon(token, Method::DELETE, &invite, None, 204)
                .await?;
            Ok(json!({"revoked": true}))
        }
        CanonOnlineRequest::SetRole {
            project_id,
            account_id,
            role,
        } => {
            let space = path(&linked(online, &project_id).await?);
            let member = format!("{space}/members/{}", encode(&account_id));
            account
                .canon(
                    token,
                    Method::PATCH,
                    &member,
                    Some(json!({"role": role})),
                    200,
                )
                .await
        }
        CanonOnlineRequest::RemoveMember {
            project_id,
            account_id,
        } => {
            let space = path(&linked(online, &project_id).await?);
            let member = format!("{space}/members/{}", encode(&account_id));
            account
                .canon(token, Method::DELETE, &member, None, 204)
                .await?;
            Ok(json!({"removed": true}))
        }
        _ => Err(GatewayApplicationError::internal()),
    }
}

async fn link_row(
    online: &CanonOnline,
    project: &str,
) -> Result<Option<Value>, GatewayApplicationError> {
    let project = project.to_owned();
    online
        .storage
        .canon_read(move |db| store::online_link_by_project(db, &project))
        .await
        .map_err(storage_error)
}
/// The space id of a linked project, else 404 `canon_online_not_linked`.
async fn linked(online: &CanonOnline, project: &str) -> Result<String, GatewayApplicationError> {
    link_row(online, project)
        .await?
        .and_then(|link| link["space_id"].as_str().map(str::to_owned))
        .ok_or_else(not_linked)
}
/// The link view of one project.
async fn view(online: &CanonOnline, project: &str) -> Result<Value, GatewayApplicationError> {
    let link = link_row(online, project).await?.ok_or_else(not_linked)?;
    Ok(json!({"link": online.view(&link)}))
}
async fn forget(online: &CanonOnline, project: String) -> Result<(), GatewayApplicationError> {
    let ctx = store::runtime_context(now());
    online
        .storage
        .canon_write(move |tx| store::online_forget(tx, &ctx, &project))
        .await
        .map_err(storage_error)?;
    online.poke();
    Ok(())
}

async fn link(
    online: &CanonOnline,
    id: &CloudIdentity,
    project: String,
    name: String,
) -> Result<Value, GatewayApplicationError> {
    let target = project.clone();
    let (linked, used) = online
        .storage
        .canon_read(move |db| {
            Ok((
                store::online_link_by_project(db, &target)?.is_some(),
                store::online_project_used(db, &target)?,
            ))
        })
        .await
        .map_err(storage_error)?;
    if linked {
        return Err(already_linked());
    }
    if used {
        return Err(not_empty("Only an empty project can be shared for now."));
    }
    let created = online
        .account
        .canon(
            &id.token,
            Method::POST,
            "/spaces",
            Some(json!({"name": name})),
            201,
        )
        .await?;
    let space = created["space"]["id"]
        .as_str()
        .ok_or_else(GatewayApplicationError::internal)?
        .to_owned();
    let (target, space_id, account_id) = (project.clone(), space.clone(), id.account_id.clone());
    let linked = online
        .storage
        .canon_write(move |tx| {
            store::online_link(tx, &target, &space_id, &account_id, "owner", now())
        })
        .await;
    let refusal = match linked {
        Ok(store::OnlineLinked::Done) => None,
        Ok(store::OnlineLinked::AlreadyLinked) => Some(already_linked()),
        Ok(store::OnlineLinked::NotEmpty) => {
            Some(not_empty("Only an empty project can be shared for now."))
        }
        Err(error) => Some(storage_error(error)),
    };
    if let Some(refusal) = refusal {
        let _ = online
            .account
            .canon(&id.token, Method::DELETE, &path(&space), None, 204)
            .await;
        return Err(refusal);
    }
    online.poke();
    view(online, &project).await
}

async fn join(
    online: &CanonOnline,
    id: &CloudIdentity,
    project: String,
    invite: String,
) -> Result<Value, GatewayApplicationError> {
    let account = &online.account;
    let target = project.clone();
    let used = online
        .storage
        .canon_read(move |db| {
            Ok(store::online_link_by_project(db, &target)?.is_some()
                || store::online_project_used(db, &target)?)
        })
        .await
        .map_err(storage_error)?;
    if used {
        return Err(not_empty("Join into a new, empty project."));
    }
    let accepted = account
        .canon(
            &id.token,
            Method::POST,
            "/invites/accept",
            Some(json!({"token": invite})),
            200,
        )
        .await?;
    let space_id = accepted["space"]["id"]
        .as_str()
        .ok_or_else(GatewayApplicationError::internal)?
        .to_owned();
    let role = accepted["space"]["role"]
        .as_str()
        .unwrap_or("viewer")
        .to_owned();
    let (target, space, account_id) = (project.clone(), space_id.clone(), id.account_id.clone());
    let linked = online
        .storage
        .canon_write(move |tx| store::online_link(tx, &target, &space, &account_id, &role, now()))
        .await
        .map_err(storage_error)?;
    match linked {
        store::OnlineLinked::Done => {}
        store::OnlineLinked::AlreadyLinked => return Err(already_linked()),
        store::OnlineLinked::NotEmpty => return Err(not_empty("Join into a new, empty project.")),
    }
    online.poke();
    view(online, &project).await
}

/// Leave and owner Unlink act on the server only as the link's own account.
pub(super) fn same_account(
    link: &Value,
    id: &CloudIdentity,
) -> Result<(), GatewayApplicationError> {
    if link["account_id"] == id.account_id.as_str() {
        return Ok(());
    }
    Err(public(
        409,
        "canon_online_account_mismatch",
        "Sign in with the account that shared this project.",
    ))
}

/// Owner Unlink deletes the space (needs the link's account); a detached or
/// non-owner link is forgotten locally, signed in or not.
async fn unlink(online: &CanonOnline, project: String) -> Result<Value, GatewayApplicationError> {
    let link = link_row(online, &project).await?.ok_or_else(not_linked)?;
    if link["state"] == "linked" && link["role"] == "owner" {
        let id = online.account.identity().await?.ok_or_else(signed_out)?;
        same_account(&link, &id)?;
        let space = link["space_id"].as_str().unwrap_or_default();
        gone_ok(
            online
                .account
                .canon(&id.token, Method::DELETE, &path(space), None, 204)
                .await,
        )?;
    }
    forget(online, project).await?;
    Ok(json!({"unlinked": true}))
}
