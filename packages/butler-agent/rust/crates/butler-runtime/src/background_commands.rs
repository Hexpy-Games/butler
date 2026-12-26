//! Background command registry: session ownership, budget, ports, viewer
//! mounts and tree lifetime.
use butler_turn::workspace::BackgroundStarted;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    future::Future,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio_util::sync::CancellationToken;

mod wake;

pub use wake::{
    CommandEnd, CommandEvents, CommandWakes, Living, Saved, WaitingCommand, WakeOn, WakeRequest,
};

// A failed background receipt may be consumed once by HTTP, then expires.
const FAILED_RECEIPT_TTL: Duration = Duration::from_secs(5);
/// Running jobs per session.
const JOB_BUDGET: usize = 4;
/// How long a start without a port waits for first output.
const FIRST_OUTPUT: Duration = Duration::from_secs(2);

/// Told the session whose jobs changed and the viewer mounts that closed.
pub type Notify = Arc<dyn Fn(&str, &[String]) + Send + Sync>;

#[derive(Default)]
pub struct BackgroundCommands {
    jobs: Mutex<HashMap<String, Arc<Job>>>,
    mounts: Mutex<HashMap<String, Mount>>,
    closed: Mutex<HashSet<String>>,
    generations: Mutex<HashMap<String, u64>>,
    starts: tokio::sync::Mutex<()>,
    notify: Mutex<Option<Notify>>,
    wakes: wake::Wakes,
}
struct Job {
    session: String,
    /// The session that started it: a subagent's jobs end with its run.
    agent: String,
    command: String,
    cwd: PathBuf,
    port: Option<u16>,
    handle: BackgroundStarted,
    created_at: String,
    failure_reported: AtomicBool,
    wake: Option<wake::JobWake>,
}
struct Mount {
    session: String,
    port: u16,
    cancel: CancellationToken,
}
#[derive(Clone)]
pub struct Target {
    pub port: u16,
    pub cancel: CancellationToken,
}
/// Why a start did not register a job.
pub enum StartError<E> {
    Refused(&'static str),
    Spawn(E),
}
impl BackgroundCommands {
    /// Admit a job for `session`, spawn it, and return after its first-output
    /// window: 2 s, or until `port` accepts a connection (at most 10 s).
    pub async fn start<E>(
        self: &Arc<Self>,
        (session, agent): (&str, &str),
        command: &str,
        (port, wake): (Option<u16>, Option<WakeRequest>),
        spawn: impl Future<Output = Result<BackgroundStarted, E>>,
    ) -> Result<Value, StartError<E>> {
        let guard = self.starts.lock().await;
        let generation = self.admit(session, port).map_err(StartError::Refused)?;
        if let Some(port) = port
            && listening(port).await
        {
            return Err(StartError::Refused("port_in_use"));
        }
        if wake.is_some() && self.sink().is_none() {
            return Err(StartError::Refused("wake_unavailable"));
        }
        let handle = spawn.await.map_err(StartError::Spawn)?;
        let id = format!("j-{}", uuid::Uuid::new_v4().simple());
        let job = Arc::new(Job {
            session: session.into(),
            agent: agent.into(),
            command: command.into(),
            cwd: handle.cwd.clone(),
            port,
            handle,
            created_at: chrono::Utc::now().to_rfc3339(),
            failure_reported: AtomicBool::new(false),
            wake: wake.as_ref().map(wake::JobWake::new),
        });
        if let Err(reason) = self.register(&id, generation, &job) {
            drop(guard);
            let _ = job.handle.process.stop().await;
            return Err(StartError::Refused(reason));
        }
        drop(guard); // The first-output window must not block another start or archive.
        let waking = match wake {
            Some(request) => match self.begin_wake(&id, &job, request).await {
                Ok(started) => Some(started),
                Err(reason) => {
                    let _ = self.stop_entry(&id, &job, true).await;
                    return Err(StartError::Refused(reason));
                }
            },
            None => None,
        };
        self.watch_exit(&job);
        self.notify(session, &[]);
        match port {
            Some(port) => {
                let _ = ready(port, &job.handle.process.cancellation()).await;
            }
            None => {
                let _ = tokio::time::timeout(FIRST_OUTPUT, job.handle.process.wait()).await;
            }
        }
        // Described first: an exit reported here has all its output in the log.
        let mut result = describe(&id, &job);
        let (log, cursor, _) = job.handle.process.log_since(0);
        result["status"] = json!("ok");
        result["log"] = json!(log);
        result["cursor"] = json!(cursor);
        if let Some(started) = waking {
            let exited = result["exited"] == true;
            self.returned(&id, &job, cursor, exited).await;
            let _ = started.send(());
        }
        Ok(result)
    }
    fn admit(&self, session: &str, port: Option<u16>) -> Result<u64, &'static str> {
        if self.closed.lock().map_err(unavailable)?.contains(session) {
            return Err("session_closed");
        }
        let jobs = self.jobs.lock().map_err(unavailable)?;
        let running = jobs.values().filter(|job| job.handle.process.is_running());
        if running.clone().filter(|job| job.session == session).count() >= JOB_BUDGET {
            return Err("background_budget_exhausted");
        }
        if port.is_some() && running.clone().any(|job| job.port == port) {
            return Err("port_in_use");
        }
        Ok(self
            .generations
            .lock()
            .map_err(unavailable)?
            .get(session)
            .copied()
            .unwrap_or_default())
    }
    fn register(&self, id: &str, generation: u64, job: &Arc<Job>) -> Result<(), &'static str> {
        let closed = self.closed.lock().map_err(unavailable)?;
        let generations = self.generations.lock().map_err(unavailable)?;
        if closed.contains(&job.session)
            || generations.get(&job.session).copied().unwrap_or_default() != generation
        {
            return Err("session_closed");
        }
        self.jobs
            .lock()
            .map_err(unavailable)?
            .insert(id.into(), job.clone());
        Ok(())
    }
    /// When a job ends, its port's viewer mounts close and its session is told.
    fn watch_exit(self: &Arc<Self>, job: &Arc<Job>) {
        let (this, job) = (Arc::downgrade(self), job.clone());
        tokio::spawn(async move {
            let _ = job.handle.process.wait().await;
            let mut finished = job.handle.finished.clone();
            let _ = finished.wait_for(Option::is_some).await;
            if let Some(this) = this.upgrade() {
                let closed = job.port.map_or_else(Vec::new, |port| {
                    this.close_mounts(|mount| mount.session == job.session && mount.port == port)
                });
                this.notify(&job.session, &closed);
            }
        });
    }
    /// Report future job changes through `notify`.
    pub fn set_notify(&self, notify: Notify) {
        if let Ok(mut slot) = self.notify.lock() {
            *slot = Some(notify);
        }
    }
    fn notify(&self, session: &str, closed: &[String]) {
        let notify = self.notify.lock().ok().and_then(|slot| slot.clone());
        if let Some(notify) = notify {
            notify(session, closed);
        }
    }
    fn job(&self, session: &str, id: &str) -> Result<Arc<Job>, &'static str> {
        self.jobs
            .lock()
            .map_err(|_| "background_unavailable")?
            .get(id)
            .filter(|job| job.session == session)
            .cloned()
            .ok_or("not_your_job")
    }
    /// This session's jobs, oldest first.
    pub fn list(&self, session: &str) -> Value {
        let mut jobs: Vec<_> = self
            .jobs
            .lock()
            .map(|jobs| {
                jobs.iter()
                    .filter(|(_, job)| job.session == session)
                    .map(|(id, job)| (job.created_at.clone(), describe(id, job)))
                    .collect()
            })
            .unwrap_or_default();
        jobs.sort_by(|left, right| left.0.cmp(&right.0));
        json!({"status":"ok","jobs":jobs.into_iter().map(|(_, job)| job).collect::<Vec<_>>()})
    }
    pub fn status(&self, session: &str, id: &str) -> Result<Value, &'static str> {
        let job = self.job(session, id)?;
        let mut result = describe(id, &job);
        result["status"] = json!("ok");
        result["cursor"] = json!(job.handle.process.log_since(u64::MAX).1);
        Ok(result)
    }
    /// The output after `since`, the `next` cursor and how the job stands.
    pub fn logs(&self, session: &str, id: &str, since: u64) -> Result<Value, &'static str> {
        let job = self.job(session, id)?;
        // Described first: an exit reported here has all its output in the log.
        let state = describe(id, &job);
        let (text, next, truncated) = job.handle.process.log_since(since);
        Ok(json!({
            "status":"ok","job_id":id,"text":text,"next":next,"truncated":truncated,
            "exited":state["exited"],"exit_code":state["exit_code"]
        }))
    }
    pub async fn input(&self, session: &str, id: &str, text: &str) -> Result<Value, &'static str> {
        let job = self.job(session, id)?;
        job.handle
            .process
            .write_stdin(text)
            .await
            .map_err(|_| "stdin_closed")?;
        Ok(json!({"status":"ok","job_id":id}))
    }
    /// TERM, a grace period, then KILL of the job's group; the job leaves the list.
    pub async fn stop(&self, session: &str, id: &str) -> Result<Value, &'static str> {
        let job = self.job(session, id)?;
        self.stop_entry(id, &job, true).await?;
        let mut result = describe(id, &job);
        result["status"] = json!("ok");
        Ok(result)
    }
    /// Stops every job `agent` started, when that agent's run ends.
    pub async fn stop_agent(&self, agent: &str) {
        let jobs: Vec<_> = self
            .jobs
            .lock()
            .map(|jobs| {
                jobs.iter()
                    .filter(|(_, job)| job.agent == agent)
                    .map(|(id, job)| (id.clone(), job.clone()))
                    .collect()
            })
            .unwrap_or_default();
        futures_util::future::join_all(jobs.iter().map(|(id, job)| self.stop_entry(id, job, true)))
            .await;
    }
    async fn stop_entry(&self, id: &str, job: &Arc<Job>, report: bool) -> Result<(), &'static str> {
        Self::mark_stopped(job);
        let failed = job.handle.process.stop().await.is_err();
        if failed && !report {
            // An event can finish before its HTTP lifecycle caller arrives.
            // Keep that receipt briefly; never cache a failure for the session's lifetime.
            tokio::time::sleep(FAILED_RECEIPT_TTL).await;
        }
        let first_failure = failed && report && !job.failure_reported.swap(true, Ordering::AcqRel);
        {
            let mut jobs = self.jobs.lock().map_err(|_| "background_unavailable")?;
            if jobs
                .get(id)
                .is_some_and(|current| Arc::ptr_eq(current, job))
            {
                jobs.remove(id);
            }
        }
        self.withdraw(id, job).await;
        self.notify(&job.session, &[]);
        // The platform supervisor retains cleanup ownership even after timeout
        // and removal here. A concurrent waiter shares this entry's completion.
        if first_failure {
            Err("background_stop_failed")
        } else {
            Ok(())
        }
    }
    /// Mount `port` for `session`'s viewer; the id is stable per session and port.
    pub fn mount(&self, session: &str, port: u16) -> Result<String, &'static str> {
        if self.closed.lock().map_err(unavailable)?.contains(session) {
            return Err("session_closed");
        }
        let id = format!("v-{:x}", Sha256::digest(format!("{session}:{port}")));
        let mut mounts = self.mounts.lock().map_err(unavailable)?;
        let mount = mounts.entry(id.clone()).or_insert_with(|| Mount {
            session: session.into(),
            port,
            cancel: CancellationToken::new(),
        });
        if mount.cancel.is_cancelled() {
            mount.cancel = CancellationToken::new();
        }
        Ok(id)
    }
    fn close_mounts(&self, closes: impl Fn(&Mount) -> bool) -> Vec<String> {
        let Ok(mut mounts) = self.mounts.lock() else {
            return Vec::new();
        };
        let closed: Vec<_> = mounts
            .iter()
            .filter(|(_, mount)| closes(mount))
            .map(|(id, _)| id.clone())
            .collect();
        for id in &closed {
            if let Some(mount) = mounts.remove(id) {
                mount.cancel.cancel();
            }
        }
        closed
    }
    pub fn target(&self, id: &str) -> Option<Target> {
        let mounts = self.mounts.lock().ok()?;
        let mount = mounts.get(id)?;
        (!mount.cancel.is_cancelled()).then(|| Target {
            port: mount.port,
            cancel: mount.cancel.clone(),
        })
    }
    pub fn has_active(&self, session: &str) -> bool {
        self.mounts.lock().is_ok_and(|mounts| {
            mounts
                .values()
                .any(|m| m.session == session && !m.cancel.is_cancelled())
        })
    }
    pub fn owned(&self, session: &str, id: &str) -> bool {
        self.mounts.lock().is_ok_and(|mounts| {
            mounts
                .get(id)
                .is_some_and(|m| m.session == session && !m.cancel.is_cancelled())
        })
    }
    /// One web artifact per mounted port.
    pub fn artifacts(&self, session: &str) -> Vec<Value> {
        self.mounts
            .lock()
            .map(|mounts| {
                mounts
                    .iter()
                    .filter(|(_, m)| m.session == session && !m.cancel.is_cancelled())
                    .map(|(id, m)| {
                        json!({
                            "id": id,
                            "session_id": session,
                            "kind": "web",
                            "title": format!("localhost:{}", m.port),
                            "url": format!("/previews/{id}/view"),
                            "open_action": "route"
                        })
                    })
                    .collect()
            })
            .unwrap_or_default()
    }
    pub fn close(&self, session: &str) {
        let Ok(mut closed) = self.closed.lock() else {
            return;
        };
        closed.insert(session.into());
        drop(closed);
        self.cancel_session(session);
    }
    /// Stops the session's jobs and closes its viewers; new jobs may still start.
    pub fn cancel_session(&self, session: &str) {
        if let Ok(mut generations) = self.generations.lock() {
            let generation = generations.entry(session.into()).or_default();
            *generation = generation.wrapping_add(1);
        }
        if let Ok(jobs) = self.jobs.lock() {
            for job in jobs.values().filter(|job| job.session == session) {
                Self::mark_stopped(job);
                job.handle.process.cancellation().cancel();
            }
        }
        self.close_mounts(|mount| mount.session == session);
    }
    pub fn reopen(&self, session: &str) {
        if let Ok(mut closed) = self.closed.lock() {
            closed.remove(session);
        }
    }
    pub async fn stop_closed(&self, session: &str) -> Result<(), &'static str> {
        self.stop_session(session, true).await
    }
    /// Event cleanup preserves a failed receipt briefly for the lifecycle caller.
    pub async fn cleanup_closed(&self, session: &str) {
        let _ = self.stop_session(session, false).await;
    }
    async fn stop_session(&self, session: &str, report: bool) -> Result<(), &'static str> {
        let jobs: Vec<_> = {
            let _start = self.starts.lock().await;
            self.jobs
                .lock()
                .map_err(|_| "background_unavailable")?
                .iter()
                .filter(|(_, job)| {
                    job.session == session && job.handle.process.cancellation().is_cancelled()
                })
                .map(|(id, job)| (id.clone(), job.clone()))
                .collect()
        }; // No global lock spans kill completion; unrelated jobs remain usable.
        // Borrowing futures run together without detaching registry mutations.
        let results = futures_util::future::join_all(
            jobs.iter()
                .map(|(id, job)| self.stop_entry(id, job, report)),
        )
        .await;
        results.into_iter().collect()
    }
    /// The viewer closes with the gateway; jobs live until Butler quits.
    pub fn shutdown(&self) {
        self.close_mounts(|_| true);
    }
}
fn unavailable<T>(_: T) -> &'static str {
    "background_unavailable"
}
fn describe(id: &str, job: &Job) -> Value {
    let exit = job.handle.process.exit();
    let mut value = json!({
        "job_id": id,
        "command": job.command,
        "cwd": job.cwd.to_string_lossy(),
        "pid": job.handle.process.pid(),
        "port": job.port,
        "created_at": job.created_at,
        "exited": exit.is_some(),
        "exit_code": exit.and_then(Result::ok).flatten(),
    });
    if let Some(moved) = job.handle.finished.borrow().as_ref()
        && !moved.is_empty()
    {
        value["sandbox_violation"] = json!(moved);
    }
    if let Some(wake) = &job.wake {
        value["wake"] = json!(wake.on.as_str());
        value["title"] = json!(wake.title);
    }
    value
}
#[allow(
    clippy::disallowed_methods,
    reason = "loopback TCP readiness/occupancy probes; no HTTP or payload"
)]
async fn listening(port: u16) -> bool {
    tokio::net::TcpStream::connect(("127.0.0.1", port))
        .await
        .is_ok()
}
async fn ready(port: u16, cancel: &CancellationToken) -> bool {
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            if cancel.is_cancelled() {
                return false;
            }
            if listening(port).await {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .unwrap_or(false)
}
