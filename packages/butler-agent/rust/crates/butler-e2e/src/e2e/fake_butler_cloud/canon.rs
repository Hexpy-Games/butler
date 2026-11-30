use super::{FakeButlerCloud, failure, pending, timestamp};
use axum::{
    Json,
    extract::ws::{CloseFrame, Message},
    http::{Method, StatusCode},
    response::{IntoResponse, Response},
};
use chrono::{Days, SecondsFormat, Utc};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashMap},
    sync::{MutexGuard, PoisonError},
};
use tokio::sync::mpsc::UnboundedSender;

mod call;

#[derive(Default)]
pub(super) struct Canon {
    pub(super) spaces: HashMap<String, Space>,
    memberships: HashMap<String, Vec<String>>,
    invite_spaces: HashMap<String, String>,
    latest_invites: HashMap<String, String>,
}

#[derive(Default)]
pub(super) struct Space {
    info: Value,
    members: Vec<Value>,
    invites: Vec<(String, Value)>,
    epics: BTreeMap<String, call::Epic>,
    backlog_revision: i64,
    pub(super) sockets: Vec<(String, UnboundedSender<Message>)>,
}

impl FakeButlerCloud {
    pub fn invite_token(&self, email: &str) -> Option<String> {
        self.canon().latest_invites.get(email).cloned()
    }

    fn canon(&self) -> MutexGuard<'_, Canon> {
        self.state
            .canon
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

impl Canon {
    pub(super) fn route(
        &mut self,
        method: Method,
        path: &str,
        account: &Value,
        device: &Value,
        body: &[u8],
    ) -> Response {
        let account_id = account["id"].as_str().unwrap_or_default();
        let email = account["email"].as_str().unwrap_or_default();
        let input = || serde_json::from_slice::<Value>(body).unwrap_or(Value::Null);
        match (&method, path) {
            (&Method::POST, "spaces") => return self.create_space(account_id, email, &input()),
            (&Method::GET, "spaces") => {
                let spaces: Vec<_> = self
                    .memberships
                    .get(account_id)
                    .into_iter()
                    .flatten()
                    .map(|id| self.spaces[id].view(account_id))
                    .collect();
                return Json(json!({"spaces": spaces})).into_response();
            }
            (&Method::POST, "invites/accept") => {
                return self.accept_invite(account_id, email, &input());
            }
            _ => {}
        }
        let Some((id, resource)) = path
            .strip_prefix("spaces/")
            .and_then(|path| path.split_once('/'))
        else {
            return failure(StatusCode::NOT_FOUND, "not_found");
        };
        // Not a member of this space id (never one, removed, or no such space): server `canon_not_member`.
        let Some(space) = self.spaces.get_mut(id) else {
            return failure(StatusCode::NOT_FOUND, "canon_not_member");
        };
        let Some(role) = space.role(account_id).map(str::to_owned) else {
            return failure(StatusCode::NOT_FOUND, "canon_not_member");
        };
        match (method, resource) {
            (Method::GET, "members") => {
                let now = timestamp();
                let invites: Vec<_> = space
                    .invites
                    .iter()
                    .filter(|(_, invite)| role == "owner" && pending(invite, &now))
                    .map(|(_, invite)| &invite["view"])
                    .collect();
                Json(json!({"members": space.members, "invites": invites})).into_response()
            }
            (Method::PATCH, path) if path.starts_with("members/") => {
                space.set_role(&role, &path["members/".len()..], &input())
            }
            (Method::POST, "invites") => {
                let n = self.invite_spaces.len();
                let token = format!("bci_fake{n}");
                let input = input();
                let email = input["email"]
                    .as_str()
                    .unwrap_or_default()
                    .trim()
                    .to_lowercase();
                let response = space.invite(&role, &input, &email, &token, n);
                if response.status() == StatusCode::CREATED {
                    self.invite_spaces.insert(token.clone(), id.to_owned());
                    self.latest_invites.insert(email, token);
                }
                response
            }
            (Method::POST, "call") => space.call(&role, account, device, body),
            (Method::DELETE, path) if path.starts_with("members/") => {
                let target = &path["members/".len()..];
                let response = space.remove(&role, account_id, target);
                if response.status() == StatusCode::NO_CONTENT
                    && let Some(spaces) = self.memberships.get_mut(target)
                {
                    spaces.retain(|space| space != id);
                }
                response
            }
            _ => failure(StatusCode::NOT_FOUND, "not_found"),
        }
    }

    fn create_space(&mut self, owner: &str, email: &str, input: &Value) -> Response {
        let name = input["name"].as_str().unwrap_or_default().trim();
        if !(1..=100).contains(&name.encode_utf16().count()) {
            return failure(StatusCode::BAD_REQUEST, "invalid_request");
        }
        let id = format!("cs_{:026}", self.spaces.len() + 1);
        let created_at = timestamp();
        let info = json!({"id": id, "name": name, "owner_account_id": owner, "created_at": created_at, "role": "owner"});
        let member =
            json!({"account_id": owner, "email": email, "role": "owner", "added_at": created_at});
        self.spaces.insert(
            id.clone(),
            Space {
                info: info.clone(),
                members: vec![member],
                ..Space::default()
            },
        );
        self.memberships
            .entry(owner.to_owned())
            .or_default()
            .push(id);
        (StatusCode::CREATED, Json(json!({"space": info}))).into_response()
    }

    fn accept_invite(&mut self, account: &str, email: &str, input: &Value) -> Response {
        let token = input["token"].as_str().unwrap_or_default();
        let now = timestamp();
        let Some(id) = self.invite_spaces.get(token) else {
            return failure(StatusCode::NOT_FOUND, "invite_invalid");
        };
        let Some(space) = self.spaces.get_mut(id) else {
            return failure(StatusCode::NOT_FOUND, "invite_invalid");
        };
        let Some((_, invite)) = space
            .invites
            .iter_mut()
            .find(|(candidate, invite)| candidate == token && pending(invite, &now))
        else {
            return failure(StatusCode::NOT_FOUND, "invite_invalid");
        };
        if invite["view"]["email"] != email {
            return failure(StatusCode::FORBIDDEN, "invite_email_mismatch");
        }
        let role = invite["view"]["role"].clone();
        invite["active"] = json!(false);
        if space.role(account).is_none() {
            space.members.push(
                json!({"account_id": account, "email": email, "role": role, "added_at": now}),
            );
            self.memberships
                .entry(account.to_owned())
                .or_default()
                .push(id.clone());
        }
        Json(json!({"space": space.view(account)})).into_response()
    }
}

impl Space {
    pub(super) fn role(&self, account: &str) -> Option<&str> {
        self.members
            .iter()
            .find(|member| member["account_id"] == account)?["role"]
            .as_str()
    }

    fn view(&self, account: &str) -> Value {
        let mut view = self.info.clone();
        view["role"] = json!(self.role(account));
        view
    }

    fn invite(
        &mut self,
        role: &str,
        input: &Value,
        email: &str,
        token: &str,
        n: usize,
    ) -> Response {
        if role != "owner" {
            return failure(StatusCode::FORBIDDEN, "canon_forbidden");
        }
        let role = input["role"].as_str().unwrap_or_default();
        if email.is_empty()
            || !matches!(role, "editor" | "viewer")
            || self.members.iter().any(|member| member["email"] == email)
        {
            return failure(StatusCode::BAD_REQUEST, "invalid_request");
        }
        for (_, invite) in &mut self.invites {
            if invite["view"]["email"] == email {
                invite["active"] = json!(false);
            }
        }
        let expires = (Utc::now() + Days::new(7)).to_rfc3339_opts(SecondsFormat::Millis, true);
        let view = json!({"id": format!("ci_{n:026}"), "email": email, "role": role, "expires_at": expires});
        self.invites
            .push((token.to_owned(), json!({"view": view, "active": true})));
        (StatusCode::CREATED, Json(json!({"invite": view}))).into_response()
    }

    fn set_role(&mut self, role: &str, account: &str, input: &Value) -> Response {
        if role != "owner" {
            return failure(StatusCode::FORBIDDEN, "canon_forbidden");
        }
        let role = input["role"].as_str().unwrap_or_default();
        if !matches!(role, "editor" | "viewer") || self.info["owner_account_id"] == account {
            return failure(StatusCode::BAD_REQUEST, "invalid_request");
        }
        let Some(member) = self
            .members
            .iter_mut()
            .find(|member| member["account_id"] == account)
        else {
            return failure(StatusCode::NOT_FOUND, "not_found");
        };
        if member["role"] != role {
            member["role"] = json!(role);
            let email = member["email"].as_str().unwrap_or_default().to_owned();
            self.sockets.retain(|(recipient, socket)| {
                if *recipient != email {
                    return !socket.is_closed();
                }
                let _ = socket.send(Message::Close(Some(CloseFrame {
                    code: 4005,
                    reason: "role".into(),
                })));
                false
            });
        }
        Json(json!({"member": {"account_id": account, "role": role}})).into_response()
    }

    /// Owner removes a member, or a member leaves; their sockets close with 4003 (server do-socket.ts).
    fn remove(&mut self, role: &str, caller: &str, account: &str) -> Response {
        if role != "owner" && caller != account {
            return failure(StatusCode::FORBIDDEN, "canon_forbidden");
        }
        if self.info["owner_account_id"] == account {
            return failure(StatusCode::BAD_REQUEST, "invalid_request");
        }
        let Some(index) = self
            .members
            .iter()
            .position(|member| member["account_id"] == account)
        else {
            return failure(StatusCode::NOT_FOUND, "not_found");
        };
        let email = self.members.remove(index)["email"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        self.sockets.retain(|(recipient, socket)| {
            if *recipient != email {
                return !socket.is_closed();
            }
            let _ = socket.send(Message::Close(Some(CloseFrame {
                code: 4003,
                reason: "removed".into(),
            })));
            false
        });
        StatusCode::NO_CONTENT.into_response()
    }
}
