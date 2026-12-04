//! One linked space: members and role, the push socket, then `changed` frames.
//! Members, socket connect and reconcile are awaited directly, each bounded by its request
//! timeouts: HTTP calls use the account client (10 s total, 5 s connect); the socket's TCP
//! connect is 5 s, and its TLS/WebSocket handshake has no timeout of its own (socket.rs,
//! unchanged). Cancellation and account wakes are seen at the wait points (backoff, idle,
//! the connected loop), not mid-request. Idle is the held socket plus a ping. No BTCC change wakes it.
use super::*;
use std::time::{Duration, Instant};

use futures_util::{SinkExt, StreamExt};
use reqwest::Method;
use tokio_tungstenite::tungstenite::Message;

const MAX_BACKOFF: Duration = Duration::from_secs(300);
const PING: Duration = Duration::from_secs(50);
const SILENT: Duration = Duration::from_secs(120);

/// Why the connected part of a pass ended.
#[derive(Clone, Copy)]
enum Outcome {
    Reconnect,
    SignedOut,
    Detached,
    Wake,
    Cancelled,
}
/// What the worker does after a pass.
enum Next {
    Exit,
    Retry,
    Wake,
    Idle,
}
enum Pause {
    Elapsed,
    Wake,
    Cancelled,
}

struct Worker {
    online: Arc<CanonOnline>,
    space: String,
    path: String,
    cancel: CancellationToken,
    wake: watch::Receiver<u64>,
    nudge: watch::Receiver<u64>,
    backoff: Duration,
    /// A token the server refused; never retried on its own.
    dead: Option<String>,
    /// Set while the signed-in account differs from the link's; warns once.
    mismatched: bool,
}
/// The signed-in identity, read once per pass.
struct Pass {
    token: String,
    account: String,
    device: String,
}

pub(super) async fn run(online: Arc<CanonOnline>, space: String, cancel: CancellationToken) {
    let mut worker = Worker {
        path: path(&space),
        wake: online.account.changes(),
        nudge: online.nudge.subscribe(),
        online,
        space,
        cancel,
        backoff: Duration::from_secs(1),
        dead: None,
        mismatched: false,
    };
    loop {
        match worker.pass().await {
            Next::Exit => {
                worker.state("offline");
                return;
            }
            Next::Wake => worker.state("offline"),
            Next::Idle => {
                if !worker.idle().await {
                    return;
                }
            }
            Next::Retry => {
                worker.state("offline");
                match worker.pause(worker.backoff).await {
                    Pause::Cancelled => return,
                    Pause::Wake => {}
                    Pause::Elapsed => worker.backoff = (worker.backoff * 2).min(MAX_BACKOFF),
                }
            }
        }
    }
}

impl Worker {
    fn state(&self, state: &'static str) {
        self.online.connect_state(&self.space, state);
    }
    fn context() -> store::Context {
        store::runtime_context(chrono::Utc::now().timestamp_millis())
    }
    /// Backoff: also ends on an account wake or a nudge (a call reached the server after a failed send).
    async fn pause(&mut self, duration: Duration) -> Pause {
        tokio::select! {
            () = self.cancel.cancelled() => Pause::Cancelled,
            changed = self.wake.changed() => if changed.is_err() { Pause::Cancelled } else { Pause::Wake },
            changed = self.nudge.changed() => if changed.is_err() { Pause::Cancelled } else { Pause::Wake },
            () = tokio::time::sleep(duration) => Pause::Elapsed,
        }
    }
    /// Signed out or another account: wait for an account wake.
    async fn idle(&mut self) -> bool {
        tokio::select! {
            () = self.cancel.cancelled() => false,
            changed = self.wake.changed() => changed.is_ok(),
        }
    }
    async fn link(&self) -> Result<Option<Value>, ()> {
        let space = self.space.clone();
        self.online
            .storage
            .canon_read(move |db| store::online_link_by_space(db, &space))
            .await
            .map_err(|_| ())
    }

    async fn pass(&mut self) -> Next {
        let link = match self.link().await {
            Ok(Some(link)) if link["state"] == "linked" => link,
            Ok(_) => return Next::Exit,
            Err(()) => return Next::Retry,
        };
        let id = match self.online.account.identity().await {
            Ok(Some(id)) if self.dead.as_deref() != Some(id.token.as_str()) => id,
            Ok(_) => {
                self.state("offline");
                return Next::Idle;
            }
            Err(_) => return Next::Retry,
        };
        let mismatched = link["account_id"] != id.account_id.as_str();
        if mismatched && !self.mismatched {
            tracing::warn!("signed-in account differs from the link's account");
        }
        self.mismatched = mismatched;
        if mismatched {
            self.state("error");
            return Next::Idle;
        }
        let pass = Pass {
            token: id.token,
            account: id.account_id,
            device: id.device_id,
        };
        match self.start(&pass, &link).await {
            Outcome::Reconnect => Next::Retry,
            Outcome::SignedOut => {
                self.dead = Some(pass.token);
                self.state("offline");
                Next::Idle
            }
            Outcome::Detached | Outcome::Cancelled => Next::Exit,
            Outcome::Wake => Next::Wake,
        }
    }

    /// Members and role, socket, placeholder reconcile; then the connected loop.
    async fn start(&mut self, pass: &Pass, link: &Value) -> Outcome {
        let members = match self.members(pass).await {
            Ok(members) => members,
            Err(outcome) => return outcome,
        };
        let role = members["members"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|member| member["account_id"] == pass.account.as_str())
            .and_then(|member| member["role"].as_str())
            .map(str::to_owned);
        let Some(role) = role else {
            return Outcome::Reconnect;
        };
        if link["role"] != role.as_str() {
            let space = self.space.clone();
            let saved = self
                .online
                .storage
                .canon_write(move |tx| store::online_set_role(tx, &space, &role))
                .await;
            if saved.is_err() {
                return Outcome::Reconnect;
            }
        }
        let base = self.online.account.base_url().to_owned();
        let socket = match socket::connect(
            &base,
            &self.path,
            &pass.token,
            self.online.account.access_headers(),
        )
        .await
        {
            Ok(socket) => socket,
            Err(socket::ConnectError::Status(401)) => return Outcome::SignedOut,
            Err(_) => return Outcome::Reconnect,
        };
        if let Err(outcome) = self.reconcile(link).await {
            socket.finish(Ok(()));
            return outcome;
        }
        // Connected means reconciled: from here every change reaches this device as a frame.
        self.state("connected");
        self.backoff = Duration::from_secs(1);
        self.connected(pass, link, socket).await
    }

    /// Members at pass start. Only a JSON `canon_not_member` detaches (§4.5); 401 signs out; anything else
    /// (a 404 `not_found` too) retries.
    async fn members(&mut self, pass: &Pass) -> Result<Value, Outcome> {
        let path = format!("{}/members", self.path);
        match self
            .online
            .account
            .canon_raw(&pass.token, Method::GET, &path, None)
            .await
        {
            Ok((200, _, body)) => Ok(body),
            Ok((401, _, _)) => Err(Outcome::SignedOut),
            Ok((404, _, body)) if body["error"]["code"] == "canon_not_member" => {
                if self.online.detach(&self.space).await {
                    Err(Outcome::Detached)
                } else {
                    Err(Outcome::Reconnect)
                }
            }
            _ => Err(Outcome::Reconnect),
        }
    }

    /// Placeholders follow the space's ids; then every view of the project re-reads once.
    async fn reconcile(&self, link: &Value) -> Result<(), Outcome> {
        let project = link["project_id"].as_str().unwrap_or_default().to_owned();
        let marks = self
            .online
            .storage
            .canon_read(store::online_marks)
            .await
            .map_err(|_| Outcome::Reconnect)?;
        let mut views = Vec::new();
        for resource in ["canon", "tags"] {
            let envelope = json!({"resource": resource, "project_id": project, "via": "app"});
            views.push(
                self.online
                    .call(link, envelope)
                    .await
                    .map_err(|error| outcome(&error))?,
            );
        }
        let ids = store::OnlineIds::of(&views[0], &views[1]);
        let ctx = Self::context();
        self.online
            .storage
            .canon_write(move |tx| store::online_reconcile(tx, &ctx, &project, &ids, marks))
            .await
            .map_err(|_| Outcome::Reconnect)
    }

    async fn connected(
        &mut self,
        pass: &Pass,
        link: &Value,
        mut socket: socket::Socket,
    ) -> Outcome {
        let mut ping = tokio::time::interval_at(tokio::time::Instant::now() + PING, PING);
        let mut last_seen = Instant::now();
        let outcome = loop {
            tokio::select! {
                () = self.cancel.cancelled() => break Outcome::Cancelled,
                frame = socket.stream.next() => {
                    last_seen = Instant::now();
                    match frame {
                        Some(Ok(Message::Text(text))) => {
                            if let Err(outcome) = self.frame(pass, link, text.as_str()).await {
                                break outcome;
                            }
                        }
                        Some(Ok(Message::Close(close))) => {
                            if close.is_some_and(|close| matches!(u16::from(close.code), 4003 | 4004)) {
                                break if self.online.detach(&self.space).await {
                                    Outcome::Detached
                                } else {
                                    Outcome::Reconnect
                                };
                            }
                            break Outcome::Reconnect;
                        }
                        Some(Ok(_)) => {}
                        Some(Err(_)) | None => break Outcome::Reconnect,
                    }
                }
                _ = ping.tick() => {
                    if last_seen.elapsed() > SILENT
                        || socket.stream.send(Message::Ping(Default::default())).await.is_err()
                    {
                        break Outcome::Reconnect;
                    }
                }
                _ = self.wake.changed() => break Outcome::Wake,
            }
        };
        socket.finish(Ok(()));
        outcome
    }

    /// A write on the space, this device's own included: placeholders and change events in one
    /// transaction. Applying is idempotent, so an own write whose response was lost still lands here.
    /// An own frame emits no change events the own write already emitted (`online_wrote`).
    async fn frame(&self, pass: &Pass, link: &Value, text: &str) -> Result<(), Outcome> {
        let frame: Value = serde_json::from_str(text).unwrap_or(Value::Null);
        if frame["type"] != "changed" {
            return Ok(());
        }
        let own = frame["actor"]["device_id"] == pass.device.as_str();
        let changes = frame["changes"].as_array().cloned().unwrap_or_default();
        let project = link["project_id"].as_str().unwrap_or_default().to_owned();
        let ctx = Self::context();
        let all = self
            .online
            .storage
            .canon_write(move |tx| store::online_apply_frame(tx, &ctx, &project, &changes, own))
            .await
            .map_err(|_| Outcome::Reconnect)?;
        if all {
            self.reconcile(link).await?;
        }
        Ok(())
    }
}

/// How a failed reconcile read ends the pass.
fn outcome(error: &GatewayApplicationError) -> Outcome {
    match error {
        GatewayApplicationError::Public { status: 401, .. } => Outcome::SignedOut,
        _ => Outcome::Reconnect,
    }
}
