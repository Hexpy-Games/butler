use serde_json::{Value, json};

use butler_turn::btcc::{
    BtccError, ContinueWorkCommand, ProjectWorkOperationIdentity, ProjectWorkOperationKind,
    WorkTurnScope, WorkView,
};

use super::super::publication::ProjectLedgerRecordOperation;
use super::super::publication::{ProjectLedgerRecordKind, ProjectLedgerRecordUpdate};
use super::codec::{self, Snapshot};
use super::publication::Projection;
use super::relation::is_open;
use super::start::binding_child;
use super::{ProjectWorkRepository, invalid};

impl ProjectWorkRepository {
    pub(super) async fn bind_open_impl(
        &self,
        scope: WorkTurnScope,
        expected: Option<String>,
    ) -> Result<Option<WorkView>, BtccError> {
        self.assert_scope(&scope)?;
        let relation = self.relation(&scope).await?;
        if let Some(binding) = relation.binding {
            let current = self
                .require_bound_relation(&scope, relation.head.as_ref(), &binding)
                .await?;
            if expected.as_deref().is_some_and(|id| id != current.view.work_id) {
                return Err(invalid("project_work_binding_identity_mismatch"));
            }
            let caller =
                self.binding_identity(&scope, expected.as_deref(), &current.view.work_id)?;
            let binding_ref = binding_ref(&current, &scope.turn_id)?;
            let child = current
                .children
                .get(&binding_ref)
                .ok_or_else(|| invalid("project_work_turn_binding_missing"))?;
            let recorded = codec::identity_from_value(
                child
                    .get("operationIdentity")
                    .ok_or_else(|| invalid("project_work_managed_record_invalid"))?,
            )?;
            self.require_receipt(
                recorded.clone(),
                binding_ref,
                ProjectLedgerRecordKind::Reference,
                Some(current.view.work_id.clone()),
            )
            .await?;
            if recorded.kind != ProjectWorkOperationKind::MutationCall
                && (recorded.kind != caller.kind || recorded.id != caller.id)
            {
                return Err(invalid("project_work_binding_identity_mismatch"));
            }
            return Ok(is_open(&current.view).then_some(current.view));
        }
        let Some(current) = relation.current else {
            return Ok(None);
        };
        if expected.as_deref().is_some_and(|id| id != current.view.work_id)
            || !is_open(&current.view)
            || current.view.session_id != scope.session_id
        {
            return Ok(None);
        }
        let identity = self.binding_identity(&scope, expected.as_deref(), &current.view.work_id)?;
        let repo = self.clone();
        let id = current.view.work_id;
        let requested_id = id.clone();
        let prepare_identity = identity.clone();
        self.publish(
            identity,
            move || async move {
                let relation = repo.relation(&scope).await?;
                let current = relation
                    .current
                    .filter(|current| {
                        current.view.work_id == requested_id
                            && is_open(&current.view)
                            && current.view.session_id == scope.session_id
                    })
                    .ok_or_else(|| invalid("project_work_continuation_target_invalid"))?;
                repo.binding_updates(
                    &current,
                    relation.head.as_ref(),
                    &scope,
                    &prepare_identity,
                )
                .await
                .map(Some)
            },
            Projection::Recover,
        )
        .await?;
        Ok(Some(self.require_current(&id).await?.view))
    }

    pub(super) async fn continue_impl(
        &self,
        command: ContinueWorkCommand,
    ) -> Result<WorkView, BtccError> {
        self.assert_scope(&command.input.scope)?;
        let identity =
            codec::mutation_identity(&command.input.mutation_call_id, &command.request_sha256);
        let repo = self.clone();
        let requested_id = command.input.work_id.clone();
        let result_id = requested_id.clone();
        let prepare_identity = identity.clone();
        self.publish(
            identity,
            move || async move {
                repo.continue_updates(&command, &requested_id, &prepare_identity)
                    .await
                    .map(Some)
            },
            Projection::Recover,
        )
        .await?;
        Ok(self.require_current(&result_id).await?.view)
    }

    /// Continuing Work already bound to the turn is a heartbeat; otherwise
    /// the turn's current open Work is bound to it.
    async fn continue_updates(
        &self,
        command: &ContinueWorkCommand,
        requested_id: &str,
        identity: &ProjectWorkOperationIdentity,
    ) -> Result<Vec<ProjectLedgerRecordUpdate>, BtccError> {
        let scope = &command.input.scope;
        let relation = self.relation(scope).await?;
        if let Some(binding) = relation.binding {
            if binding.view.work_id != requested_id {
                return Err(invalid("project_work_turn_already_bound"));
            }
            self.require_bound_relation(scope, relation.head.as_ref(), &binding)
                .await?;
            let fresh = self.require_current(requested_id).await?;
            return Ok(vec![self.heartbeat_update(&fresh, identity).await?]);
        }
        if relation
            .current
            .as_ref()
            .is_none_or(|current| current.view.work_id != requested_id)
        {
            return Err(invalid("project_work_continuation_target_invalid"));
        }
        let current = self.require_current(requested_id).await?;
        if !is_open(&current.view) || current.view.session_id != scope.session_id {
            return Err(invalid("project_work_continuation_target_invalid"));
        }
        self.binding_updates(&current, relation.head.as_ref(), scope, identity)
            .await
    }

    async fn binding_updates(
        &self,
        current: &Snapshot,
        head: Option<&Snapshot>,
        scope: &WorkTurnScope,
        identity: &ProjectWorkOperationIdentity,
    ) -> Result<Vec<ProjectLedgerRecordUpdate>, BtccError> {
        if binding_ref(current, &scope.turn_id).is_ok() {
            return Ok(vec![self.heartbeat_update(current, identity).await?]);
        }
        let at = self.recorded_at(identity.clone()).await?;
        let mut updates = Vec::new();
        if let Some(head) = head
            && head.view.work_id != current.view.work_id
        {
            let mut view = head.view.clone();
            view.updated_at.clone_from(&at);
            let binding_refs = head
                .manifest
                .get("bindingRefs")
                .and_then(Value::as_array)
                .cloned()
                .ok_or_else(|| invalid("project_work_managed_record_invalid"))?;
            updates.push(
                self.manifest_update(super::write::ManifestPublicationInput {
                    prior: Some(head),
                    view: &view,
                    identity,
                    binding_refs: Value::Array(binding_refs),
                    session_head: false,
                    revisions: &codec::revisions(&head.manifest),
                    operation: ProjectLedgerRecordOperation::Update,
                })
                .await?,
            );
        }
        let (id, child) = binding_child(
            &scope.turn_id,
            &scope.session_id,
            &current.view.work_id,
            1,
            identity,
            &at,
        );
        let mut view = current.view.clone();
        view.updated_at = at;
        let mut refs = current
            .manifest
            .get("bindingRefs")
            .and_then(Value::as_array)
            .ok_or_else(|| invalid("project_work_managed_record_invalid"))?
            .clone();
        refs.push(json!({"bindingRevisionId":id,"turnId":scope.turn_id,"revision":1}));
        updates.push(
            self.manifest_update(super::write::ManifestPublicationInput {
                prior: Some(current),
                view: &view,
                identity,
                binding_refs: Value::Array(refs),
                session_head: true,
                revisions: &codec::revisions(&current.manifest),
                operation: ProjectLedgerRecordOperation::Update,
            })
            .await?,
        );
        if let Some(update) = self
            .child_update(
                &view.work_id,
                &id,
                ProjectLedgerRecordKind::Reference,
                "Guided Work Turn binding 1".into(),
                child,
            )
            .await?
        {
            updates.push(update);
        }
        Ok(updates)
    }

    pub(super) async fn heartbeat_update(
        &self,
        current: &Snapshot,
        identity: &ProjectWorkOperationIdentity,
    ) -> Result<ProjectLedgerRecordUpdate, BtccError> {
        let mut view = current.view.clone();
        view.updated_at = self.recorded_at(identity.clone()).await?;
        self.manifest_update(super::write::ManifestPublicationInput {
            prior: Some(current),
            view: &view,
            identity,
            binding_refs: current
                .manifest
                .get("bindingRefs")
                .cloned()
                .ok_or_else(|| invalid("project_work_managed_record_invalid"))?,
            session_head: current
                .manifest
                .get("sessionHead")
                .and_then(Value::as_bool)
                .unwrap_or(true),
            revisions: &codec::revisions(&current.manifest),
            operation: ProjectLedgerRecordOperation::Update,
        })
        .await
    }

    fn binding_identity(
        &self,
        scope: &WorkTurnScope,
        expected: Option<&str>,
        resolved: &str,
    ) -> Result<ProjectWorkOperationIdentity, BtccError> {
        let id = codec::record_id("binding", &format!("{}\0{}\0{resolved}", scope.turn_id, 1));
        let digest = codec::request_digest(
            &json!({
                "scope": {"appProjectId":self.scope.app_project_id,"ledgerProjectId":self.scope.ledger_project_id,"ledgerRoot":self.scope.ledger_root},
                "expectedWorkId":expected, "resolvedWorkId":resolved, "priorBinding":null,
            }),
            &self.shared.ledger.collation,
        )?;
        Ok(ProjectWorkOperationIdentity {
            kind: ProjectWorkOperationKind::BindingRevision,
            id,
            request_sha256: digest,
            mutation_call_id: None,
        })
    }

    pub(super) async fn require_receipt(
        &self,
        identity: ProjectWorkOperationIdentity,
        id: String,
        kind: ProjectLedgerRecordKind,
        parent: Option<String>,
    ) -> Result<(), BtccError> {
        let outcome = self
            .publish(identity, || async { Ok(None) }, Projection::Recover)
            .await?;
        if outcome.skipped
            || !outcome
                .targets
                .iter()
                .any(|item| item.id == id && item.kind == kind && item.parent_id == parent)
        {
            return Err(invalid("project_work_occurrence_receipt_missing"));
        }
        Ok(())
    }

    async fn require_bound_relation(
        &self,
        scope: &WorkTurnScope,
        head: Option<&Snapshot>,
        binding: &Snapshot,
    ) -> Result<Snapshot, BtccError> {
        if head.is_none_or(|head| head.view.work_id != binding.view.work_id) {
            return Err(invalid("project_work_turn_binding_stale"));
        }
        let current = self.require_current(&binding.view.work_id).await?;
        if !is_open(&current.view)
            || current.view.session_id != scope.session_id
            || binding_ref(&current, &scope.turn_id).is_err()
        {
            return Err(invalid("project_work_turn_binding_stale"));
        }
        Ok(current)
    }
}

fn binding_ref(snapshot: &Snapshot, turn_id: &str) -> Result<String, BtccError> {
    snapshot
        .manifest
        .get("bindingRefs")
        .and_then(Value::as_array)
        .and_then(|items| {
            items
                .iter()
                .find(|item| item.get("turnId").and_then(Value::as_str) == Some(turn_id))
        })
        .and_then(|item| item.get("bindingRevisionId"))
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| invalid("project_work_turn_binding_missing"))
}
