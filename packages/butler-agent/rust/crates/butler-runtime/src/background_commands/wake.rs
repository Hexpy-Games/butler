//! A command that wakes the conversation which started it: its new stdout lines and its end become events for the attached App.
use super::{BackgroundCommands, Job};
use butler_log::redact_log_line;
use butler_platform::background_process::{Line, Lines};
use serde_json::Value;
use std::{
    sync::{
        Arc, Mutex, OnceLock, Weak,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio::sync::{oneshot, watch};
use tokio_util::sync::CancellationToken;

/// Lines arriving within this time of the first one are reported together.
const COLLECT: Duration = Duration::from_secs(1);
/// How long an event the App could not save waits for the next attempt, unless an App attaches earlier.
const SAVE_RETRY: Duration = Duration::from_secs(30);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum WakeOn {
    Exit,
    Output,
}

impl WakeOn {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "exit" => Some(Self::Exit),
            "output" => Some(Self::Output),
            _ => None,
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Exit => "exit",
            Self::Output => "output",
        }
    }
}

/// What a waking command was started with: its later replies keep this permission and run context.
#[derive(Clone)]
pub struct WakeRequest {
    pub on: WakeOn,
    /// The command's name, shown above the replies it starts.
    pub title: String,
    pub access: String,
    pub schedule_run: Option<Value>,
    pub started_by: Vec<String>,
}
pub struct WaitingCommand {
    pub job: String,
    pub chat: String,
    pub command: String,
    pub request: WakeRequest,
}
pub struct CommandEnd {
    pub exit_code: Option<i32>,
    pub last_line: String,
}
/// `ended` closes the wait; `end` is missing when the conversation already read it.
pub struct CommandEvents {
    pub job: String,
    pub lines: Vec<Line>,
    pub cut: Option<u64>,
    pub end: Option<CommandEnd>,
    pub ended: bool,
}
/// Whether a job is still registered. A job is registered before its wait is saved.
pub type Living = Arc<dyn Fn(&str) -> bool + Send + Sync>;
pub type Saved<'a> = futures_util::future::BoxFuture<'a, Result<(), String>>;

/// Where the events are kept until the conversation can answer them. The App implements it.
pub trait CommandWakes: Send + Sync {
    /// Before the command's exit is watched.
    fn waiting(&self, command: WaitingCommand) -> Saved<'_>;
    fn record(&self, events: CommandEvents) -> Saved<'_>;
    /// The conversation read the log range `from..to`, and with `end` how the command finished.
    fn read(&self, job: String, from: u64, to: u64, end: bool) -> Saved<'_>;
    /// A stopped command never wakes.
    fn withdraw(&self, job: String) -> Saved<'_>;
    /// Commands that still wait but are not living ended with the previous process.
    fn reconcile(&self, living: Living) -> Saved<'_>;
}

/// The attached App, and what must reach the next one.
pub(super) struct Wakes {
    sink: Mutex<Option<Weak<dyn CommandWakes>>>,
    attached: watch::Sender<u64>,
    unsent: Mutex<Vec<String>>,
    stopping: OnceLock<CancellationToken>,
}

impl Default for Wakes {
    fn default() -> Self {
        Self {
            sink: Mutex::new(None),
            attached: watch::Sender::new(0),
            unsent: Mutex::new(Vec::new()),
            stopping: OnceLock::new(),
        }
    }
}

pub(super) struct JobWake {
    pub(super) on: WakeOn,
    pub(super) title: String,
    stopped: AtomicBool,
    state: tokio::sync::Mutex<WakeState>,
}

impl JobWake {
    pub(super) fn new(request: &WakeRequest) -> Self {
        Self {
            on: request.on,
            title: request.title.clone(),
            stopped: AtomicBool::new(false),
            state: tokio::sync::Mutex::default(),
        }
    }
}

#[derive(Default)]
struct WakeState {
    end_read: bool,
    saved: bool,
}

impl BackgroundCommands {
    /// Ends seen after this token is cancelled belong to Butler's own shutdown.
    pub fn stops_with(&self, stopping: CancellationToken) {
        let _ = self.wakes.stopping.set(stopping);
    }
    pub async fn attach_wakes(self: &Arc<Self>, sink: Arc<dyn CommandWakes>) {
        if let Ok(mut slot) = self.wakes.sink.lock() {
            *slot = Some(Arc::downgrade(&sink));
        }
        let unsent = self
            .wakes
            .unsent
            .lock()
            .map(|mut unsent| std::mem::take(&mut *unsent))
            .unwrap_or_default();
        for id in unsent {
            if sink.withdraw(id.clone()).await.is_err() {
                self.keep_unsent(&id);
            }
        }
        let registry = Arc::downgrade(self);
        let living: Living = Arc::new(move |id| {
            registry
                .upgrade()
                .is_none_or(|this| this.jobs.lock().map_or(true, |jobs| jobs.contains_key(id)))
        });
        if let Err(error) = sink.reconcile(living).await {
            tracing::warn!(%error, "background command waits were not reconciled");
        }
        self.wakes.attached.send_modify(|count| *count += 1);
    }
    pub(super) fn sink(&self) -> Option<Arc<dyn CommandWakes>> {
        self.wakes.sink.lock().ok()?.as_ref()?.upgrade()
    }
    fn keep_unsent(&self, id: &str) {
        if let Ok(mut unsent) = self.wakes.unsent.lock() {
            unsent.push(id.into());
        }
    }
    pub(super) async fn begin_wake(
        self: &Arc<Self>,
        id: &str,
        job: &Arc<Job>,
        request: WakeRequest,
    ) -> Result<oneshot::Sender<()>, &'static str> {
        let sink = self.sink().ok_or("wake_unavailable")?;
        sink.waiting(WaitingCommand {
            job: id.into(),
            chat: job.session.clone(),
            command: redact_log_line(&job.command),
            request,
        })
        .await
        .map_err(|_| "wake_unavailable")?;
        // A stop that landed before the row existed found nothing to withdraw.
        if let Some(wake) = &job.wake
            && wake.stopped.load(Ordering::Acquire)
        {
            self.withdraw(id, job).await;
            return Err("wake_unavailable");
        }
        let (sender, started) = oneshot::channel();
        tokio::spawn(watch(Arc::downgrade(self), id.into(), job.clone(), started));
        Ok(sender)
    }
    async fn save_events(
        &self,
        id: &str,
        job: &Job,
        wake: &JobWake,
        ended: bool,
    ) -> Result<(), String> {
        let mut state = wake.state.lock().await;
        if wake.stopped.load(Ordering::Acquire) {
            return Ok(());
        }
        let stopping = self
            .wakes
            .stopping
            .get()
            .is_some_and(CancellationToken::is_cancelled);
        let process = &job.handle.process;
        let lines = if wake.on == WakeOn::Output {
            process.lines()
        } else {
            Lines::default()
        };
        // During Butler's own shutdown the wait stays, so the next start reports the restart instead of a failure.
        let closes = ended && !stopping;
        let end = (closes && !state.end_read).then(|| CommandEnd {
            exit_code: process.exit().and_then(Result::ok).flatten(),
            last_line: redact_log_line(&process.last_line()),
        });
        if lines.is_empty() && !closes {
            return Ok(());
        }
        let sink = self.sink().ok_or("No App is attached")?;
        let saves = !lines.is_empty() || end.is_some();
        let taken = lines.end();
        sink.record(CommandEvents {
            job: id.into(),
            cut: lines.cut.map(|cut| cut.0),
            lines: lines
                .kept
                .into_iter()
                .map(|line| Line {
                    text: redact_log_line(&line.text),
                    ..line
                })
                .collect(),
            end,
            ended: closes,
        })
        .await?;
        process.take_lines(taken);
        state.saved |= saves;
        Ok(())
    }
    /// The conversation got the log range `since..next`, and with `exited` how the command finished.
    async fn note_read(
        &self,
        id: &str,
        job: &Job,
        state: &mut WakeState,
        (since, next, exited): (u64, u64, bool),
    ) {
        let from = job.handle.process.forget_lines(since, next);
        state.end_read |= exited;
        if state.saved
            && let Some(sink) = self.sink()
            && let Err(error) = sink.read(id.into(), from, next, exited).await
        {
            tracing::warn!(%error, "a read background event stayed queued");
        }
    }
    /// The start call's result returned the log up to `next`.
    pub(super) async fn returned(&self, id: &str, job: &Job, next: u64, exited: bool) {
        if let Some(wake) = &job.wake {
            let mut state = wake.state.lock().await;
            self.note_read(id, job, &mut state, (0, next, exited)).await;
        }
    }
    /// [`Self::logs`] for `agent`, which does not wake again for what it reads here.
    pub async fn read_logs(
        &self,
        session: &str,
        agent: &str,
        id: &str,
        since: u64,
    ) -> Result<Value, &'static str> {
        let job = self.job(session, id)?;
        let Some(wake) = job.wake.as_ref().filter(|_| job.agent == agent) else {
            return self.logs(session, id, since);
        };
        let mut state = wake.state.lock().await;
        let result = self.logs(session, id, since)?;
        let next = result["next"].as_u64().unwrap_or(since);
        let exited = result["exited"] == true;
        self.note_read(id, &job, &mut state, (since, next, exited))
            .await;
        Ok(result)
    }
    /// The ends `agent` saw in job descriptions do not wake it again.
    pub async fn read_ends(&self, session: &str, agent: &str, described: &[Value]) {
        for value in described.iter().filter(|value| value["exited"] == true) {
            let id = value["job_id"].as_str().unwrap_or_default();
            let Ok(job) = self.job(session, id) else {
                continue;
            };
            if job.agent == agent
                && let Some(wake) = &job.wake
            {
                let mut state = wake.state.lock().await;
                self.note_read(id, &job, &mut state, (0, 0, true)).await;
            }
        }
    }
    pub(super) fn mark_stopped(job: &Job) {
        if job.handle.process.is_running()
            && let Some(wake) = &job.wake
        {
            wake.stopped.store(true, Ordering::Release);
        }
    }
    pub(super) async fn withdraw(&self, id: &str, job: &Job) {
        let Some(wake) = &job.wake else { return };
        if !wake.stopped.load(Ordering::Acquire) {
            return;
        }
        let _state = wake.state.lock().await;
        let withdrawn = match self.sink() {
            Some(sink) => sink.withdraw(id.into()).await.is_ok(),
            None => false,
        };
        if !withdrawn {
            self.keep_unsent(id);
        }
    }
}

async fn watch(
    registry: Weak<BackgroundCommands>,
    id: String,
    job: Arc<Job>,
    started: oneshot::Receiver<()>,
) {
    // The start call's own result comes first; a dropped start returned nothing.
    let _ = started.await;
    let Some(wake) = job.wake.as_ref() else {
        return;
    };
    let process = &job.handle.process;
    loop {
        tokio::select! {
            biased;
            _ = process.wait() => {}
            () = process.next_line(), if wake.on == WakeOn::Output => {
                let _ = tokio::time::timeout(COLLECT, process.wait()).await;
            }
        }
        let ended = !process.is_running();
        loop {
            let Some(this) = registry.upgrade() else {
                return;
            };
            let mut attached = this.wakes.attached.subscribe();
            if this.save_events(&id, &job, wake, ended).await.is_ok() {
                break;
            }
            drop(this);
            let _ = tokio::time::timeout(SAVE_RETRY, attached.changed()).await;
        }
        if ended {
            return;
        }
    }
}
