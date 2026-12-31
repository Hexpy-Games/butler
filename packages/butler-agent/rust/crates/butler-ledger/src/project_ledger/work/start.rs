use serde_json::{Value, json};

use butler_turn::btcc::{
    BtccError, DurableWorkStatus as WorkStatus, ProjectWorkLocateInput,
    ProjectWorkOperationIdentity, StartWorkCommand, WorkOrigin, WorkScope, WorkView,
};

use super::super::publication::ProjectLedgerRecordOperation;
use super::super::publication::{ProjectLedgerRecordKind, ProjectLedgerRecordUpdate};
use super::codec;
use super::codec::Snapshot;
use super::publication::Projection;
use super::relation::{Relation, has_binding, is_open, is_session_head};
use super::{ProjectWorkRepository, invalid};

impl ProjectWorkRepository {
    pub(super) async fn start_impl(
        &self,
        command: StartWorkCommand,
    ) -> Result<WorkView, BtccError> {
        self.start_with_policy(command, false).await
    }

    pub(super) async fn start_with_policy(
        &self,
        command: StartWorkCommand,
        handoff: bool,
    ) -> Result<WorkView, BtccError> {
        self.assert_scope(&command.input.scope)?;
        let identity =
            codec::mutation_identity(&command.input.mutation_call_id, &command.request_sha256);
        let work_id = codec::record_id("work", &command.input.mutation_call_id);
        let repo = self.clone();
        let prepare_identity = identity.clone();
        let requested_id = work_id.clone();
        self.publish(
            identity,
            move || async move {
                repo.start_updates(&command, &requested_id, &prepare_identity, handoff)
                    .await
                    .map(Some)
            },
            Projection::Recover,
        )
        .await?;
        Ok(self.require_current(&work_id).await?.view)
    }

    /// A new open Work bound to the turn, with updates for superseded Works.
    async fn start_updates(
        &self,
        command: &StartWorkCommand,
        work_id: &str,
        identity: &ProjectWorkOperationIdentity,
        handoff: bool,
    ) -> Result<Vec<ProjectLedgerRecordUpdate>, BtccError> {
        let scope = &command.input.scope;
        let relation = self.relation(scope).await?;
        if relation.binding.is_some() && !handoff {
            return Err(invalid("project_work_turn_already_bound"));
        }
        if self.read_current(work_id).await?.is_some() {
            return Err(invalid("project_work_occurrence_receipt_missing"));
        }
        let at = self.recorded_at(identity.clone()).await?;
        let original = self
            .shared
            .projection
            .load_original_request(scope.clone())
            .await?;
        if original.turn_id != scope.turn_id {
            return Err(invalid("project_work_origin_turn_mismatch"));
        }
        let view = opening_view(
            self,
            scope,
            &command.input.objective,
            work_id,
            &original.message_id,
            &at,
        );
        let binding_revision =
            super::handoff::next_binding_revision(relation.binding.as_ref(), &scope.turn_id);
        let (binding_id, binding) = binding_child(
            &scope.turn_id,
            &scope.session_id,
            work_id,
            binding_revision,
            identity,
            &at,
        );
        let mut updates = self
            .retire_priors(
                &relation,
                &scope.session_id,
                &scope.turn_id,
                work_id,
                identity,
                &at,
            )
            .await?;
        updates.push(
            self.manifest_update(super::write::ManifestPublicationInput {
                prior: None,
                view: &view,
                identity,
                binding_refs: json!([{"bindingRevisionId":binding_id,"turnId":scope.turn_id,"revision":binding_revision}]),
                session_head: true,
                revisions: &codec::Revisions::default(),
                operation: ProjectLedgerRecordOperation::Create,
            })
            .await?,
        );
        if let Some(child) = self
            .child_update(
                work_id,
                &binding_id,
                ProjectLedgerRecordKind::Reference,
                "Guided Work Turn binding 1".into(),
                binding,
            )
            .await?
        {
            updates.push(child);
        }
        Ok(updates)
    }

    /// The head, the binding and the session's closable open Works, with the closable ids.
    async fn retire_candidates(
        &self,
        relation: &Relation,
        session: &str,
        turn: &str,
        new_work_id: &str,
    ) -> Result<(Vec<Snapshot>, Vec<String>), BtccError> {
        let closable = self
            .shared
            .projection
            .closable_open_works(ProjectWorkLocateInput {
                scope: self.scope.clone(),
                session_id: Some(session.to_owned()),
                turn_id: Some(turn.to_owned()),
            })
            .await?;
        let mut works = relation.head.iter().cloned().collect::<Vec<_>>();
        if let Some(binding) = &relation.binding
            && works
                .first()
                .is_none_or(|head| head.view.work_id != binding.view.work_id)
        {
            works.push(binding.clone());
        }
        let extra = closable
            .iter()
            .filter(|id| {
                id.as_str() != new_work_id && !works.iter().any(|work| &work.view.work_id == *id)
            })
            .cloned()
            .collect::<Vec<_>>();
        if !extra.is_empty() {
            let (additional, _) = self.session_works(session, Some(&extra)).await?;
            works.extend(additional);
        }
        Ok((works, closable))
    }

    pub(super) async fn retire_priors(
        &self,
        relation: &Relation,
        session: &str,
        turn: &str,
        new_work_id: &str,
        identity: &ProjectWorkOperationIdentity,
        at: &str,
    ) -> Result<Vec<ProjectLedgerRecordUpdate>, BtccError> {
        let (works, closable) = self
            .retire_candidates(relation, session, turn, new_work_id)
            .await?;
        let mut updates = Vec::new();
        for prior in works {
            if prior.view.work_id == new_work_id {
                continue;
            }
            let close = is_open(&prior.view) && closable.contains(&prior.view.work_id);
            if !is_session_head(&prior) && !has_binding(&prior, turn) && !close {
                continue;
            }
            let mut bindings = prior
                .manifest
                .get("bindingRefs")
                .and_then(Value::as_array)
                .cloned()
                .ok_or_else(|| invalid("project_work_managed_record_invalid"))?;
            let bound =
                |binding: &&mut Value| binding.get("turnId").and_then(Value::as_str) == Some(turn);
            for binding in bindings.iter_mut().filter(bound) {
                crate::project_ledger::work_json::set_field(
                    binding,
                    "isCurrent",
                    Value::Bool(false),
                );
            }
            let mut view = prior.view.clone();
            view.updated_at = at.into();
            if close {
                view.status = WorkStatus::Abandoned;
                view.latest_disposition = None;
            }
            updates.push(
                self.manifest_update(super::write::ManifestPublicationInput {
                    prior: Some(&prior),
                    view: &view,
                    identity,
                    binding_refs: Value::Array(bindings),
                    session_head: false,
                    revisions: &codec::revisions(&prior.manifest),
                    operation: ProjectLedgerRecordOperation::Update,
                })
                .await?,
            );
        }
        Ok(updates)
    }
}

pub(super) fn binding_child(
    turn_id: &str,
    session_id: &str,
    work_id: &str,
    revision: u64,
    identity: &ProjectWorkOperationIdentity,
    at: &str,
) -> (String, Value) {
    let id = codec::record_id("binding", &format!("{turn_id}\0{revision}\0{work_id}"));
    let child = json!({
        "schema": "butler.btcc-project-work-binding.v1",
        "workId": work_id,
        "operationIdentity": codec::identity_value(identity),
        "binding": {
            "bindingRevisionId": id, "turnId":turn_id, "sessionId":session_id,
            "revision":revision, "boundAt":at,
        },
    });
    (id, child)
}

pub(super) fn opening_view(
    repo: &ProjectWorkRepository,
    scope: &butler_turn::btcc::WorkTurnScope,
    objective: &str,
    work_id: &str,
    message_id: &str,
    at: &str,
) -> WorkView {
    WorkView {
        work_id: work_id.into(),
        session_id: scope.session_id.clone(),
        scope: WorkScope::Project {
            project_ref: repo.scope.app_project_id.clone(),
        },
        origin: WorkOrigin {
            turn_id: scope.turn_id.clone(),
            message_id: message_id.into(),
        },
        objective: objective.into(),
        status: WorkStatus::Open,
        current_stage: None,
        allowed_next_stages: butler_turn::btcc::allowed_next_work_stages(None),
        action_progress: Vec::new(),
        current_plan: None,
        latest_checkpoint: None,
        latest_plan_review: None,
        latest_result_review: None,
        latest_completion_validation: None,
        latest_disposition: None,
        effect_watermark: None,
        effect_blockers: None,
        result_refs: Vec::new(),
        created_at: at.into(),
        updated_at: at.into(),
    }
}
