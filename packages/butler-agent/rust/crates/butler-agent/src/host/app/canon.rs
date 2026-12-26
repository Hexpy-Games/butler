//! Host-owned BTCC adapter; every SQL operation stays on its owning lane.
mod canon_sidebar;
mod online;
mod progress;
mod proposals;
mod queue;
mod requests;
use crate::host::canon_online::CanonOnline;
use butler_canon::{store, work_queries::Query};
use butler_gateway::gateway::{
    AppCanonConflict, AppCanonEvent, AppCanonPort, AppCanonRequest, AppCanonResource,
    AppCanonTagExists, ApplicationFuture, GatewayApplicationError,
};
use butler_turn::btcc::{BtccStorage, StorageError};
use serde_json::{Value, json};
use std::sync::Arc;

pub(crate) struct AppCanon {
    storage: BtccStorage,
    ledger: progress::ProjectReader,
    feed_after: Arc<std::sync::atomic::AtomicI64>,
    /// Set once when Canon online starts (Butler account on); linked projects route through it.
    online: std::sync::OnceLock<Arc<CanonOnline>>,
}
impl AppCanon {
    pub(crate) fn new(
        storage: BtccStorage,
        ledger: butler_ledger::project_ledger::ProjectLedger,
    ) -> Self {
        Self {
            storage,
            ledger: progress::ProjectReader::new(ledger),
            feed_after: Arc::new(std::sync::atomic::AtomicI64::new(0)),
            online: std::sync::OnceLock::new(),
        }
    }
}
impl AppCanon {
    pub(crate) fn storage(&self) -> BtccStorage {
        self.storage.clone()
    }
    pub(crate) fn attach_online(&self, online: Arc<CanonOnline>) {
        let _ = self.online.set(online);
    }
}
impl AppCanonPort for AppCanon {
    fn proposal(&self, action: String, input: Value) -> ApplicationFuture<Value> {
        proposals::execute(self.storage.clone(), action, input)
    }
    fn canon_operation(
        &self,
        operation: butler_gateway::gateway::AppCanonOperation,
    ) -> ApplicationFuture<Value> {
        let (storage, ledger, after) = (
            self.storage.clone(),
            self.ledger.clone(),
            self.feed_after.clone(),
        );
        Box::pin(async move {
            // A delivered step is judged by its links, which the feed may not have reached.
            if matches!(&operation, butler_gateway::gateway::AppCanonOperation::StepTurnEnded { outcome, .. } if outcome == "delivered")
                && let Err(error) = progress::catch_up(&storage, &ledger, &after).await
            {
                tracing::warn!(%error, "Canon feed did not catch up before a step ended");
            }
            canon_sidebar::execute(storage, ledger, operation).await
        })
    }
    fn git_links(&self, project: String) -> ApplicationFuture<Vec<store::GitLink>> {
        let storage = self.storage.clone();
        Box::pin(async move {
            storage
                .canon_read(move |db| store::git::of_project(db, &project))
                .await
                .map_err(error)
        })
    }
    fn epic_git_links(&self, epic: String) -> ApplicationFuture<Vec<store::GitLink>> {
        let storage = self.storage.clone();
        Box::pin(async move {
            storage
                .canon_read(move |db| store::git::of_epic(db, &epic))
                .await
                .map_err(error)
        })
    }
    fn git_observed(&self, links: Vec<store::GitLink>) -> ApplicationFuture<()> {
        let storage = self.storage.clone();
        Box::pin(async move {
            if links.is_empty() {
                return Ok(());
            }
            storage
                .canon_write(move |tx| store::git::observed(tx, &links))
                .await
                .map_err(error)
        })
    }
    fn session_epics(&self, sessions: Vec<String>) -> ApplicationFuture<Vec<Vec<String>>> {
        let storage = self.storage.clone();
        Box::pin(async move {
            storage
                .canon_read(move |db| {
                    let mut stmt = db.prepare(Query::ConversationWork.sql())?;
                    sessions
                        .into_iter()
                        .map(|session| {
                            Ok(stmt
                                .query_map([session], |r| r.get::<_, String>("id"))?
                                .collect::<rusqlite::Result<Vec<_>>>()?)
                        })
                        .collect()
                })
                .await
                .map_err(error)
        })
    }
    fn admit(
        &self,
        delegate: butler_gateway::gateway::AppCanonDelegate,
        capability: String,
    ) -> ApplicationFuture<Value> {
        requests::admit(self.storage.clone(), delegate, capability)
    }
    fn execute(&self, request: AppCanonRequest) -> ApplicationFuture<Value> {
        requests::execute(
            self.storage.clone(),
            self.ledger.clone(),
            self.online.get().cloned(),
            request,
        )
    }
    fn project_scope(&self, resource: AppCanonResource, id: String) -> ApplicationFuture<String> {
        let storage = self.storage.clone();
        Box::pin(async move {
            storage
                .canon_read(move |db| store::api::project_scope(db, store_resource(resource), &id))
                .await
                .map_err(error)
        })
    }
    fn epic_by_number(&self, project: String, number: i64) -> ApplicationFuture<String> {
        let storage = self.storage.clone();
        Box::pin(async move {
            storage
                .canon_read(move |db| store::api::epic_by_number(db, &project, number))
                .await
                .map_err(error)
        })
    }
    fn online(&self, resource: AppCanonResource, id: String) -> ApplicationFuture<bool> {
        let storage = self.storage.clone();
        Box::pin(async move {
            let mut request = AppCanonRequest {
                resource,
                id,
                input: None,
                delegate: None,
            };
            Ok(matches!(
                online::route(&storage, &mut request).await?,
                online::Route::Cloud(_)
            ))
        })
    }
    fn wake_replay(&self) {
        self.storage.notify_changes();
    }
    fn changes(&self) -> Option<tokio::sync::watch::Receiver<()>> {
        Some(self.storage.subscribe_changes())
    }
    fn reconcile(&self) -> ApplicationFuture<()> {
        Box::pin(progress::reconcile(
            self.storage.clone(),
            self.ledger.clone(),
            self.feed_after.clone(),
        ))
    }
    fn unpublished(&self, after: i64) -> ApplicationFuture<Vec<AppCanonEvent>> {
        let storage = self.storage.clone();
        Box::pin(async move {
            storage
                .canon_read(move |db| {
                    let mut stmt = db.prepare(Query::UnpublishedOutbox.sql())?;
                    let rows = stmt
                        .query_map(rusqlite::params![after, 256], |r| {
                            Ok((
                                r.get::<_, i64>(0)?,
                                r.get::<_, String>(1)?,
                                r.get::<_, String>(2)?,
                            ))
                        })?
                        .collect::<rusqlite::Result<Vec<_>>>()?;
                    rows.into_iter()
                        .map(|(seq, topic, payload)| {
                            Ok(AppCanonEvent {
                                seq,
                                topic,
                                payload: serde_json::from_str(&payload)?,
                            })
                        })
                        .collect()
                })
                .await
                .map_err(error)
        })
    }
    fn published(&self, seqs: Vec<i64>) -> ApplicationFuture<()> {
        let storage = self.storage.clone();
        Box::pin(async move {
            storage
                .canon_write(move |tx| store::mark_outbox_published(tx, &seqs))
                .await
                .map_err(error)
        })
    }
}
pub(crate) fn error(error: StorageError) -> GatewayApplicationError {
    let StorageError::Port {
        code,
        message,
        source,
    } = &error
    else {
        return GatewayApplicationError::internal_from(error);
    };
    let status = match *code {
        "permission" => 403,
        "conflict" | "tag_exists" | "running" => 409,
        "work_model_not_found" => 404,
        "invalid_rank" | "work_model_invalid" | "canon_online_unsupported" => 400,
        _ => return GatewayApplicationError::internal_from(error),
    };
    let source = if *code == "tag_exists" {
        source
            .as_deref()
            .and_then(|s| s.downcast_ref::<store::Error>())
            .and_then(|e| match e {
                store::Error::TagExists { existing } => Some(Arc::new(AppCanonTagExists {
                    existing: existing.clone(),
                })
                    as Arc<dyn std::error::Error + Send + Sync>),
                _ => None,
            })
    } else if *code == "conflict" {
        source
            .as_deref()
            .and_then(|s| s.downcast_ref::<store::Error>())
            .and_then(|e| match e {
                store::Error::Conflict { current } => current["revision"]
                    .as_i64()
                    .or_else(|| current["graph_revision"].as_i64()),
                _ => None,
            })
            .map(|revision| {
                Arc::new(AppCanonConflict { revision }) as Arc<dyn std::error::Error + Send + Sync>
            })
    } else {
        None
    };
    GatewayApplicationError::Public {
        status,
        code: (*code).into(),
        message: message.clone(),
        source,
    }
}

fn store_resource(resource: AppCanonResource) -> store::api::Resource {
    use AppCanonResource::{
        Activity, AllowGrant, BacklogOrder, Canon, CheckCriterion, Comment, CreateEpic, CreatePlan,
        CreateTag, DeleteEpic, DeleteTag, DenyGrant, EditEpic, EditPlan, EditPriorities, EditTag,
        Epic, EpicProgress, Grants, List, Plan, PlanOrder, Priorities, ProposeNewSpec, ProposeSpec,
        RevokeGrant, Spec, Tags,
    };
    match resource {
        List => store::api::Resource::List,
        Spec => store::api::Resource::Spec,
        Activity => store::api::Resource::Activity,
        Comment => store::api::Resource::Comment,
        ProposeSpec => store::api::Resource::ProposeSpec,
        ProposeNewSpec => store::api::Resource::ProposeNewSpec,
        CheckCriterion => store::api::Resource::CheckCriterion,
        Grants => store::api::Resource::Grants,
        AllowGrant => store::api::Resource::AllowGrant,
        DenyGrant => store::api::Resource::DenyGrant,
        RevokeGrant => store::api::Resource::RevokeGrant,
        Tags => store::api::Resource::Tags,
        CreateTag => store::api::Resource::CreateTag,
        EditTag => store::api::Resource::EditTag,
        DeleteTag => store::api::Resource::DeleteTag,
        Priorities => store::api::Resource::Priorities,
        EditPriorities => store::api::Resource::EditPriorities,
        Canon => store::api::Resource::Canon,
        Plan => store::api::Resource::Plan,
        Epic | EpicProgress => store::api::Resource::Epic,
        CreatePlan => store::api::Resource::CreatePlan,
        EditPlan => store::api::Resource::EditPlan,
        CreateEpic => store::api::Resource::CreateEpic,
        EditEpic => store::api::Resource::EditEpic,
        DeleteEpic => store::api::Resource::DeleteEpic,
        PlanOrder => store::api::Resource::PlanOrder,
        BacklogOrder => store::api::Resource::BacklogOrder,
    }
}
