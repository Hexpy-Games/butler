use parking_lot::Mutex as StdMutex;
use std::{panic::AssertUnwindSafe, sync::Arc};

use futures_util::FutureExt;

use tokio::{
    sync::{Mutex, mpsc, oneshot},
    task::JoinHandle,
};

use super::{AutomationRunListView, AutomationRunResult};
use crate::gateway::application::{AppApplication, GatewayApplicationError};

const CAPACITY: usize = 64;

#[derive(Clone)]
pub(crate) struct AutomationRunOwner {
    inner: Arc<Inner>,
}
struct Inner {
    admission: Mutex<Admission>,
    task: StdMutex<Option<JoinHandle<()>>>,
}
struct Admission {
    sender: Option<mpsc::Sender<Command>>,
}
enum Command {
    #[cfg(feature = "e2e-fixtures")]
    E2ePanic { reply: oneshot::Sender<()> },
    Initialize {
        app: Box<AppApplication>,
        reply: oneshot::Sender<Result<(), GatewayApplicationError>>,
    },
    Run {
        id: String,
        trigger: &'static str,
        stop: Option<String>,
        reply: oneshot::Sender<Result<AutomationRunResult, GatewayApplicationError>>,
    },
    Due {
        reply: oneshot::Sender<Result<AutomationRunListView, GatewayApplicationError>>,
    },
}

impl AutomationRunOwner {
    #[cfg(feature = "e2e-fixtures")]
    pub(crate) async fn inject_panic(&self) -> Result<(), GatewayApplicationError> {
        let (reply, completion) = oneshot::channel();
        self.admit(Command::E2ePanic { reply }).await?;
        completion
            .await
            .map_err(GatewayApplicationError::internal_from)
    }

    pub(crate) fn start() -> Self {
        let (sender, receiver) = mpsc::channel(CAPACITY);
        let task = tokio::spawn(run(receiver));
        Self {
            inner: Arc::new(Inner {
                admission: Mutex::new(Admission {
                    sender: Some(sender),
                }),
                task: StdMutex::new(Some(task)),
            }),
        }
    }
    pub(crate) async fn initialize(
        &self,
        app: AppApplication,
    ) -> Result<(), GatewayApplicationError> {
        let (reply_tx, reply_rx) = oneshot::channel();
        self.admit(Command::Initialize {
            app: Box::new(app),
            reply: reply_tx,
        })
        .await?;
        reply_rx
            .await
            .map_err(GatewayApplicationError::internal_from)?
    }
    pub(crate) async fn execute(
        &self,
        id: String,
        trigger: &'static str,
        stop: Option<String>,
    ) -> Result<AutomationRunResult, GatewayApplicationError> {
        let (reply_tx, reply_rx) = oneshot::channel();
        self.admit(Command::Run {
            id,
            trigger,
            stop,
            reply: reply_tx,
        })
        .await?;
        reply_rx
            .await
            .map_err(GatewayApplicationError::internal_from)?
    }
    pub(crate) async fn due(&self) -> Result<AutomationRunListView, GatewayApplicationError> {
        let (reply_tx, reply_rx) = oneshot::channel();
        self.admit(Command::Due { reply: reply_tx }).await?;
        reply_rx
            .await
            .map_err(GatewayApplicationError::internal_from)?
    }
    pub(crate) async fn close(&self) -> Result<(), GatewayApplicationError> {
        let sender = self.inner.admission.lock().await.sender.take();
        drop(sender);
        let task = self.inner.task.lock().take();
        if let Some(task) = task {
            task.await.map_err(GatewayApplicationError::internal_from)?;
        }
        Ok(())
    }

    async fn admit(&self, command: Command) -> Result<(), GatewayApplicationError> {
        let admission = self.inner.admission.lock().await;
        admission
            .sender
            .as_ref()
            .ok_or_else(|| {
                GatewayApplicationError::public(
                    503,
                    "service_stopping",
                    "Service is stopping. Try again.",
                )
            })?
            .send(command)
            .await
            .map_err(GatewayApplicationError::internal_from)
    }
}

async fn run(mut receiver: mpsc::Receiver<Command>) {
    let mut app = None;
    while let Some(command) = receiver.recv().await {
        let operation = async {
            match command {
                #[cfg(feature = "e2e-fixtures")]
                Command::E2ePanic { reply: _reply } => {
                    super::super::faults::panic_owner();
                }
                Command::Initialize { app: value, reply } => {
                    let result = if app.is_some() {
                        Err(GatewayApplicationError::internal())
                    } else {
                        app = Some(*value);
                        Ok(())
                    };
                    let _ = reply.send(result);
                }
                Command::Run {
                    id,
                    trigger,
                    stop,
                    reply,
                } => {
                    let result = match app.as_ref() {
                        Some(app) => app.execute_automation(id, trigger, stop).await,
                        None => Err(GatewayApplicationError::internal()),
                    };
                    let _ = reply.send(result);
                }
                Command::Due { reply } => {
                    let result = match app.as_ref() {
                        Some(app) => app.execute_due_automations().await,
                        None => Err(GatewayApplicationError::internal()),
                    };
                    let _ = reply.send(result);
                }
            }
        };
        if let Err(payload) = AssertUnwindSafe(operation).catch_unwind().await {
            super::super::panic_isolation::report("automation-owner", payload.as_ref());
        }
    }
}
