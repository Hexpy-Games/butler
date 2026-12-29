//! Watch-driven account and catalog events.
use super::{
    AppIdentityClock, AppModelCatalogPort, AppSettingsFactsProvider, AppSetupPort, AppStorage,
    EventSubscribers, events,
};
use parking_lot::Mutex;
use serde_json::{Map, Value};
use std::{future::Future, sync::Arc};
use tokio::{sync::watch, task::JoinHandle};
use tokio_util::sync::CancellationToken;

#[derive(Default)]
pub(super) struct WatchRelays {
    account: AccountRelay,
    catalog: CatalogRelay,
}

impl WatchRelays {
    pub(super) async fn close(&self) {
        self.account.0.close().await;
        self.catalog.0.close().await;
    }
}

#[derive(Default)]
struct AccountRelay(Relay);

impl AccountRelay {
    fn start(
        &self,
        setup: Arc<dyn AppSetupPort>,
        storage: AppStorage,
        subscribers: EventSubscribers,
        clock: Arc<dyn AppIdentityClock>,
    ) {
        self.0.start(
            setup.chatgpt_revision(),
            storage,
            subscribers,
            clock,
            "setup.chatgpt_account_changed",
            move || {
                let setup = setup.clone();
                async move {
                    let account = setup.chatgpt_account().await.ok()?;
                    match serde_json::json!({"status":account.status}) {
                        Value::Object(payload) => Some(payload),
                        _ => None,
                    }
                }
            },
        );
    }
}

#[derive(Default)]
struct CatalogRelay(Relay);

impl CatalogRelay {
    fn start(
        &self,
        catalog: &dyn AppModelCatalogPort,
        settings_facts: Arc<dyn AppSettingsFactsProvider>,
        storage: AppStorage,
        subscribers: EventSubscribers,
        clock: Arc<dyn AppIdentityClock>,
    ) {
        self.0.start(
            catalog.revision(),
            storage,
            subscribers,
            clock,
            "model_catalog.updated",
            move || {
                let settings_facts = settings_facts.clone();
                async move {
                    let _ = settings_facts.refresh().await;
                    Some(Map::new())
                }
            },
        );
    }
}

#[derive(Default)]
struct Relay {
    running: Mutex<Option<(CancellationToken, JoinHandle<()>)>>,
}

impl Relay {
    fn start<F>(
        &self,
        mut revision: watch::Receiver<u64>,
        storage: AppStorage,
        subscribers: EventSubscribers,
        clock: Arc<dyn AppIdentityClock>,
        kind: &'static str,
        payload: impl Fn() -> F + Send + 'static,
    ) where
        F: Future<Output = Option<Map<String, Value>>> + Send,
    {
        revision.borrow_and_update();
        let stop = CancellationToken::new();
        let stopped = stop.clone();
        let task = tokio::spawn(async move {
            loop {
                tokio::select! {
                    changed = revision.changed() => if changed.is_err() { break; },
                    () = stopped.cancelled() => break,
                }
                revision.borrow_and_update();
                let Some(payload) = payload().await else {
                    continue;
                };
                let subscribers = subscribers.clone();
                let now = clock.now_iso();
                let _ = storage
                    .execute(move |db| {
                        events::append(db, &subscribers, kind, None, payload, &now).map(|_| ())
                    })
                    .await;
            }
        });
        if let Some((previous, _)) = self.running.lock().replace((stop, task)) {
            previous.cancel();
        }
    }

    async fn close(&self) {
        let running = self.running.lock().take();
        if let Some((stop, task)) = running {
            stop.cancel();
            let _ = task.await;
        }
    }
}

pub(super) fn start(application: &super::AppApplication) {
    application.setup_readiness.start(
        application.dependencies.setup.readiness(),
        application.storage.clone(),
        application.subscribers.clone(),
        application.dependencies.identity_clock.clone(),
    );
    application.watch_relays.account.start(
        application.dependencies.setup.clone(),
        application.storage.clone(),
        application.subscribers.clone(),
        application.dependencies.identity_clock.clone(),
    );
    application.watch_relays.catalog.start(
        application.dependencies.model_catalog.as_ref(),
        application.dependencies.settings_facts.clone(),
        application.storage.clone(),
        application.subscribers.clone(),
        application.dependencies.identity_clock.clone(),
    );
}
