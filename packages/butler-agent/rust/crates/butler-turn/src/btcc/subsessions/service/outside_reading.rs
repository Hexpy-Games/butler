use super::SubsessionService;
use crate::btcc::{BtccError, PolicyRole, TurnRecord, user_schedule};
use serde_json::Value;
use std::collections::HashSet;

pub(super) fn prior_relation_id(prior: Option<&str>) -> Option<String> {
    let prior: Value = serde_json::from_str(prior?).ok()?;
    prior.get("relation_id")?.as_str().map(str::to_owned)
}

/// What a turn inherits from the sessions whose text it is handed.
#[derive(Debug)]
pub struct InheritedReading {
    /// The sessions the handed text came from.
    pub sources: Vec<String>,
    /// The user's words that ordered the result's work (Butler result turn only).
    pub ordered_by: Option<String>,
}

impl SubsessionService {
    /// `None` when the turn is handed nothing that came from outside reading, or a user-made schedule owns the work.
    pub async fn inherited_reading(
        &self,
        turn: &TurnRecord,
        role: &PolicyRole,
        schedule_owned: bool,
    ) -> Result<Option<InheritedReading>, BtccError> {
        if schedule_owned || user_schedule(&turn.context) {
            return Ok(None);
        }
        let delegated = matches!(role, PolicyRole::Steward | PolicyRole::Worker);
        let result = turn.context.get("subsessionResult");
        let id = result
            .and_then(|result| result.get("result_id"))
            .and_then(Value::as_str)
            .or_else(|| {
                turn.original_message_id
                    .strip_prefix("worker-result-message:")
            });
        let mut starts = Vec::new();
        if let Some(id) = id {
            let child = self.repository.result_child(id.into()).await?;
            let Some(child) = child else {
                return Ok(Some(InheritedReading {
                    sources: Vec::new(),
                    ordered_by: None,
                }));
            };
            if !delegated && self.owning_schedule(&child).await?.is_some() {
                return Ok(None);
            }
            starts.push(child);
        }
        if delegated {
            starts.extend(self.handed_in_sessions(&turn.session_id).await?);
        }
        if starts.is_empty() {
            return Ok(None);
        }
        let sources = self.expand_sources(starts).await?;
        if !self.sources_read_outside(&sources).await? {
            return Ok(None);
        }
        let ordered_by = if !delegated && let Some(child) = sources.first() {
            self.user_request(child).await?
        } else {
            None
        };
        Ok(Some(InheritedReading {
            sources,
            ordered_by,
        }))
    }

    /// Whether a finished child's result, returned by a delegation tool, came from outside reading.
    pub(super) async fn result_read_outside(&self, child_session: &str) -> Result<bool, BtccError> {
        if self.owning_schedule(child_session).await?.is_some() {
            return Ok(false);
        }
        let sources = self.expand_sources(vec![child_session.to_owned()]).await?;
        self.sources_read_outside(&sources).await
    }

    pub async fn outside_calls(
        &self,
        session: String,
    ) -> Result<Vec<(String, String, String)>, BtccError> {
        Ok(self.repository.outside_calls(session).await?)
    }

    pub async fn relation_child(&self, relation: String) -> Result<Option<String>, BtccError> {
        Ok(self
            .repository
            .relation_by_id(relation)
            .await?
            .map(|stored| stored.child_session_id))
    }

    async fn handed_in_sessions(&self, session: &str) -> Result<Vec<String>, BtccError> {
        let Some(relation) = self.repository.by_child(session.into()).await? else {
            return Ok(Vec::new());
        };
        let mut sessions = Vec::new();
        if let Some(task) = relation.packet.task.filter(|task| !task.inputs.is_empty()) {
            let ids = task.inputs.into_iter().map(|input| input.task).collect();
            sessions = self.repository.task_children(ids).await?;
        }
        if let Some(id) = prior_relation_id(relation.packet.prior_context.as_deref())
            && let Some(relation) = self.repository.relation_by_id(id).await?
        {
            sessions.push(relation.child_session_id);
        }
        Ok(sessions)
    }

    async fn expand_sources(&self, starts: Vec<String>) -> Result<Vec<String>, BtccError> {
        let mut visited = HashSet::new();
        let mut sources = Vec::new();
        let mut pending = std::collections::VecDeque::from(starts);
        while let Some(session) = pending.pop_front() {
            if visited.insert(session.clone()) {
                pending.extend(self.handed_in_sessions(&session).await?);
                sources.push(session);
            }
        }
        Ok(sources)
    }

    async fn sources_read_outside(&self, sources: &[String]) -> Result<bool, BtccError> {
        for source in sources {
            if self.repository.read_outside(source.clone()).await? {
                return Ok(true);
            }
        }
        Ok(false)
    }
}
