//! Canon port over the existing BTCC storage lanes.
use super::{ApplicationFuture, GatewayApplicationError};
use butler_canon::store::GitLink;
use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppCanonResource {
    Canon,
    List,
    Spec,
    Activity,
    Comment,
    ProposeSpec,
    ProposeNewSpec,
    CheckCriterion,
    Grants,
    AllowGrant,
    DenyGrant,
    RevokeGrant,
    Plan,
    Epic,
    EpicProgress,
    CreatePlan,
    EditPlan,
    CreateEpic,
    EditEpic,
    DeleteEpic,
    PlanOrder,
    BacklogOrder,
    Tags,
    CreateTag,
    EditTag,
    DeleteTag,
    Priorities,
    EditPriorities,
}

/// The capabilities a delegated request needs; `None`: not delegable.
pub fn delegate_capabilities(
    resource: AppCanonResource,
    input: Option<&Value>,
) -> Option<Vec<&'static str>> {
    use AppCanonResource::{
        Activity, Canon, Comment, CreateEpic, CreatePlan, CreateTag, EditEpic, EditPlan, Epic,
        List, Plan, ProposeNewSpec, ProposeSpec, Spec, Tags,
    };
    // Pull requests are linked in the App only.
    if input.is_some_and(|input| input.get("prs").is_some()) {
        return None;
    }
    let capability = match resource {
        Canon | List | Plan | Epic | Spec | Activity | Tags => "canon.read",
        EditEpic => return edit_epic_capabilities(input?),
        EditPlan => {
            let keys = input?.as_object()?;
            (keys.keys().all(|key| {
                matches!(
                    key.as_str(),
                    "expected_revision" | "title" | "description" | "due_on"
                )
            }) && keys
                .keys()
                .any(|key| matches!(key.as_str(), "title" | "description" | "due_on")))
            .then_some("canon.plan.edit")?
        }
        Comment => "canon.epic.comment",
        CreateEpic => {
            let git = input.is_some_and(|input| {
                input.get("branches").is_some() || input.get("commits").is_some()
            });
            let mut capabilities = vec!["canon.epic.create"];
            if git {
                capabilities.push("canon.epic.git");
            }
            return Some(capabilities);
        }
        CreatePlan => "canon.plan.create",
        CreateTag => "canon.tag.create",
        ProposeSpec | ProposeNewSpec => "canon.spec.propose",
        _ => return None,
    };
    Some(vec![capability])
}

fn edit_epic_capabilities(input: &Value) -> Option<Vec<&'static str>> {
    let keys = input.as_object()?;
    let git = keys.contains_key("branches") || keys.contains_key("commits");
    let rest: Vec<&str> = keys
        .keys()
        .map(String::as_str)
        .filter(|key| !matches!(*key, "branches" | "commits" | "expected_revision"))
        .collect();
    let mut capabilities = Vec::new();
    if rest == ["status"] {
        capabilities.push("canon.epic.status");
    } else if rest.iter().all(|key| {
        matches!(
            *key,
            "title" | "description" | "plan_id" | "before_id" | "tags" | "priority"
        )
    }) {
        if !rest.is_empty() {
            capabilities.push("canon.epic.edit");
        }
    } else {
        return None;
    }
    if git {
        capabilities.push("canon.epic.git");
    }
    (!capabilities.is_empty()).then_some(capabilities)
}

#[derive(Clone, Debug)]
pub struct AppCanonRequest {
    pub resource: AppCanonResource,
    pub id: String,
    pub input: Option<Value>,
    pub delegate: Option<AppCanonDelegate>,
}
#[derive(Clone, Debug)]
pub struct AppCanonDelegate {
    pub name: String,
    pub title: String,
}
#[derive(Clone, Debug)]
pub struct AppCanonEvent {
    pub seq: i64,
    pub topic: String,
    pub payload: Value,
}
#[derive(Debug, thiserror::Error)]
#[error("work model revision conflict")]
pub struct AppCanonConflict {
    pub revision: i64,
}

#[derive(Debug, thiserror::Error)]
#[error("tag already exists")]
pub struct AppCanonTagExists {
    pub existing: Value,
}

pub const APP_PERSON_ID: &str = "app-user";

#[derive(Clone, Debug)]
pub enum AppCanonOperation {
    ActivitySince {
        at: i64,
        limit: usize,
    },
    Queue {
        session_id: String,
        action: String,
        input: Value,
    },
    StepTurnEnded {
        op_id: String,
        outcome: String,
        /// The Turn that ended, when one did: its delegations can still finish the step.
        turn_id: Option<String>,
    },
    SessionDeleted {
        session_hint: String,
        op_id: String,
    },
    BoundSessions,
    Link {
        work_id: String,
        session_id: Option<String>,
        new_session_id: String,
    },
    PendingQueue {
        after: i64,
    },
    Pending {
        after: String,
    },
    Applied {
        op_id: String,
        revision: i64,
    },
}

pub trait AppCanonPort: Send + Sync + 'static {
    fn admit(&self, _delegate: AppCanonDelegate, _capability: String) -> ApplicationFuture<Value> {
        Box::pin(async { Err(GatewayApplicationError::internal()) })
    }
    fn proposal(&self, action: String, _input: Value) -> ApplicationFuture<Value> {
        Box::pin(async move {
            if matches!(action.as_str(), "open" | "turns" | "attention") {
                Ok(serde_json::json!([]))
            } else {
                Err(GatewayApplicationError::internal())
            }
        })
    }
    fn canon_operation(&self, _operation: AppCanonOperation) -> ApplicationFuture<Value> {
        Box::pin(async { Err(GatewayApplicationError::internal()) })
    }
    /// The stored Git links of a project's epics.
    fn git_links(&self, _project: String) -> ApplicationFuture<Vec<GitLink>> {
        Box::pin(async { Ok(Vec::new()) })
    }
    fn epic_git_links(&self, _epic: String) -> ApplicationFuture<Vec<GitLink>> {
        Box::pin(async { Ok(Vec::new()) })
    }
    fn git_observed(&self, _links: Vec<GitLink>) -> ApplicationFuture<()> {
        Box::pin(async { Ok(()) })
    }
    fn session_epics(&self, sessions: Vec<String>) -> ApplicationFuture<Vec<Vec<String>>> {
        Box::pin(async move { Ok(sessions.into_iter().map(|_| Vec::new()).collect()) })
    }
    fn execute(&self, _request: AppCanonRequest) -> ApplicationFuture<Value> {
        Box::pin(async { Err(GatewayApplicationError::internal()) })
    }
    /// Indexed identity lookup only; never constructs an inspector or its cards.
    fn project_scope(&self, _resource: AppCanonResource, _id: String) -> ApplicationFuture<String> {
        Box::pin(async { Err(GatewayApplicationError::internal()) })
    }
    /// The epic a project's task number names.
    fn epic_by_number(&self, _project: String, _number: i64) -> ApplicationFuture<String> {
        Box::pin(async { Err(GatewayApplicationError::internal()) })
    }
    /// Whether the request's project is an online project (its Canon lives on butler-cloud).
    fn online(&self, _resource: AppCanonResource, _id: String) -> ApplicationFuture<bool> {
        Box::pin(async { Ok(false) })
    }
    /// Retry durable pending work after its application locks become available.
    /// This is a memory-only signal, with no database mutation.
    fn wake_replay(&self) {}
    fn changes(&self) -> Option<tokio::sync::watch::Receiver<()>> {
        None
    }
    fn reconcile(&self) -> ApplicationFuture<()> {
        Box::pin(async { Ok(()) })
    }
    fn unpublished(&self, _after: i64) -> ApplicationFuture<Vec<AppCanonEvent>> {
        Box::pin(async { Ok(Vec::new()) })
    }
    fn published(&self, _seqs: Vec<i64>) -> ApplicationFuture<()> {
        Box::pin(async { Ok(()) })
    }
}
#[derive(Default)]
pub struct UnavailableCanon;
impl AppCanonPort for UnavailableCanon {}
