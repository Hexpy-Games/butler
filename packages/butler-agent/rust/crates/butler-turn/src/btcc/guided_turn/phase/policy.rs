use butler_core::tool_protocol::ToolName;
use serde_json::{Map, Value};

use crate::btcc::{AccessMode, TurnOptions, TurnRecord};

use super::super::work::GuidedPreparationError;

mod access;
pub use access::project_turn_access_mode;

/// The role a guided turn runs as; other stored names are kept verbatim.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PolicyRole {
    Butler,
    Steward,
    Worker,
    Other(String),
}

impl PolicyRole {
    fn parse(value: String) -> Self {
        match value.as_ref() {
            "butler" => Self::Butler,
            "steward" => Self::Steward,
            "worker" => Self::Worker,
            _ => Self::Other(value),
        }
    }

    /// The role name.
    pub fn as_str(&self) -> &str {
        match self {
            Self::Butler => "butler",
            Self::Steward => "steward",
            Self::Worker => "worker",
            Self::Other(value) => value,
        }
    }
}

impl std::fmt::Display for PolicyRole {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.as_str())
    }
}

#[derive(Clone, Debug)]
pub struct GuidedExecutionPolicy {
    pub turn_options: TurnOptions,
    pub role: PolicyRole,
    pub access_mode: AccessMode,
    pub tracking_mode: String,
    pub required_profiles: Vec<String>,
    pub required_tools: Vec<String>,
    pub workspace_path: String,
    pub project_id: Option<String>,
    /// The turn is the user's own message in a sidebar chat: the Butler's
    /// root session of App kind `chat`, outside any project, not a schedule
    /// run. Its Butler answers instantly or delegates.
    pub chat_session: bool,
    pub(crate) subsession: Option<SubsessionPolicy>,
}

/// The delegated-subsession part of an execution policy.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SubsessionPolicy {
    pub(crate) root_session_id: Option<String>,
    /// `executionMode`, when it is a string.
    pub(crate) execution_mode: Option<String>,
    /// `mutationScope`, when it is an array of strings.
    pub(crate) mutation_scope: Option<Vec<String>>,
}

impl SubsessionPolicy {
    /// Reads the policy's `subsession` entry (parse boundary: the context
    /// document is untyped JSON).
    // Passthrough: context document assembled by the context assembler, persisted verbatim; typed reads use ButlerContext.
    fn read(value: &Value) -> Self {
        let mutation_scope = value
            .get("mutationScope")
            .and_then(Value::as_array)
            .and_then(|values| {
                values
                    .iter()
                    .map(|value| value.as_str().map(str::to_owned))
                    .collect::<Option<Vec<_>>>()
            });
        Self {
            root_session_id: value
                .get("rootSessionId")
                .and_then(Value::as_str)
                .map(str::to_owned),
            execution_mode: value
                .get("executionMode")
                .and_then(Value::as_str)
                .map(str::to_owned),
            mutation_scope,
        }
    }
}

impl GuidedExecutionPolicy {
    /// Whether this policy belongs to a delegated subsession.
    pub fn has_subsession(&self) -> bool {
        self.subsession.is_some()
    }

    /// The file scope a delegated Worker alone owns; other roles have no Task scope.
    pub fn worker_mutation_scope(&self) -> Option<&[String]> {
        if self.role != PolicyRole::Worker {
            return None;
        }
        self.subsession.as_ref()?.mutation_scope.as_deref()
    }

    /// Root chats own their usage; legacy children retain unknown lineage.
    pub fn usage_root<'a>(&'a self, session_id: &'a str) -> Option<&'a str> {
        match &self.subsession {
            None => Some(session_id),
            Some(subsession) => subsession.root_session_id.as_deref(),
        }
    }

    /// Only the main chat's Butler may read and change canon; delegated
    /// sessions never get the canon tools.
    pub fn canon_writer(&self) -> bool {
        self.role == PolicyRole::Butler && self.subsession.is_none()
    }

    /// Main chat usage or the writing session policy role verbatim.
    pub fn usage_role(&self) -> &str {
        if self.role.as_str() == "butler" {
            "main"
        } else {
            self.role.as_str()
        }
    }

    /// Reads the turn's execution policy, or the butler default when the
    /// context carries none, never widening the access mode the model
    /// selection admitted. The context document is untyped JSON (passthrough
    /// of the context assembler), so this is its parse boundary.
    pub(crate) fn from_turn(
        turn: &TurnRecord,
        default_workspace: &str,
    ) -> Result<Self, GuidedPreparationError> {
        let admitted = access(
            turn.model_selection
                .controls
                .get("accessMode")
                .and_then(Value::as_str)
                .unwrap_or("read_only"),
        );
        let context = turn
            .context
            .as_object()
            .ok_or(GuidedPreparationError::Contract("invalid_butler_context"))?;
        let project_ref = context
            .get("projectRef")
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty());
        let Some(mut raw) = context
            .get("executionPolicy")
            .filter(|value| !value.is_null())
            .cloned()
        else {
            return Ok(default_policy(
                context,
                admitted,
                project_ref,
                default_workspace,
            ));
        };
        let policy = raw
            .as_object_mut()
            .ok_or(GuidedPreparationError::Contract("invalid_execution_policy"))?;
        if let Some(project) = project_ref
            && !policy.get("projectId").is_some_and(truthy)
        {
            policy.insert("projectId".into(), Value::String(project.into()));
        }
        let access_mode = policy
            .get("accessMode")
            .and_then(Value::as_str)
            .map(access)
            .unwrap_or(AccessMode::ReadOnly)
            .narrower(admitted);
        policy.insert(
            "accessMode".into(),
            Value::String(access_mode.as_str().into()),
        );
        let role = PolicyRole::parse(string(policy, "role")?);
        let project_id = policy
            .get("projectId")
            .and_then(Value::as_str)
            .map(str::to_owned);
        let subsession = policy
            .get("subsession")
            .filter(|value| truthy(value))
            .map(SubsessionPolicy::read);
        let chat_session = role == PolicyRole::Butler
            && subsession.is_none()
            && project_id.as_deref().is_none_or(str::is_empty)
            && policy.get("sessionKind").and_then(Value::as_str) == Some("chat")
            && !context.get("scheduleRun").is_some_and(truthy);
        Ok(Self {
            turn_options: turn_options(policy)?,
            role,
            access_mode,
            tracking_mode: string(policy, "trackingMode")?,
            required_profiles: strings(policy, "requiredNativeToolProfiles"),
            // A turn stored by an earlier version may require a tool this one no longer has.
            required_tools: strings(policy, "requiredNativeTools")
                .into_iter()
                .filter(|name| ToolName::parse(name).is_some())
                .collect(),
            workspace_path: string(policy, "workspacePath")?,
            project_id,
            chat_session,
            subsession,
        })
    }
}

fn turn_options(policy: &Map<String, Value>) -> Result<TurnOptions, GuidedPreparationError> {
    policy
        .get("turnOptions")
        .map_or(Ok(TurnOptions::default()), |value| {
            serde_json::from_value(value.clone())
                .map_err(|_| GuidedPreparationError::Contract("invalid_execution_policy"))
        })
}

/// The butler policy of a turn without one: ledger tracking with a project,
/// local tracking otherwise, in the baseline workspace scope.
/// (The context document is untyped JSON; see [`GuidedExecutionPolicy::from_turn`].)
fn default_policy(
    // Passthrough: context document assembled by the context assembler, persisted verbatim; typed reads use ButlerContext.
    context: &Map<String, Value>,
    admitted: AccessMode,
    project_ref: Option<&str>,
    default_workspace: &str,
) -> GuidedExecutionPolicy {
    let workspace = context
        .get("baselineObservationScopeRefs")
        .and_then(Value::as_array)
        .and_then(|values| {
            values
                .iter()
                .filter_map(Value::as_str)
                .find_map(|value| value.strip_prefix("workspace:"))
        })
        .unwrap_or(default_workspace);
    let tracking = if project_ref.is_some() {
        "ledger"
    } else {
        "local"
    };
    GuidedExecutionPolicy {
        turn_options: TurnOptions::default(),
        role: PolicyRole::Butler,
        access_mode: admitted,
        tracking_mode: tracking.into(),
        required_profiles: Vec::new(),
        required_tools: Vec::new(),
        workspace_path: workspace.into(),
        project_id: project_ref.map(str::to_owned),
        chat_session: false,
        subsession: None,
    }
}

impl GuidedExecutionPolicy {
    pub(crate) fn has_project_id(&self) -> bool {
        self.project_id
            .as_deref()
            .is_some_and(|value| !value.is_empty())
    }
}

fn access(value: &str) -> AccessMode {
    AccessMode::parse(value).unwrap_or(AccessMode::ReadOnly)
}
fn string(map: &Map<String, Value>, key: &str) -> Result<String, GuidedPreparationError> {
    map.get(key)
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or(GuidedPreparationError::Contract("invalid_execution_policy"))
}
fn strings(map: &Map<String, Value>, key: &str) -> Vec<String> {
    map.get(key)
        .and_then(Value::as_array)
        .map(|array| {
            array
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}
// Passthrough: context document assembled by the context assembler, persisted verbatim; typed reads use ButlerContext.
fn truthy(value: &Value) -> bool {
    !matches!(value, Value::Null | Value::Bool(false))
        && !matches!(value, Value::String(text) if text.is_empty())
        && !matches!(value, Value::Number(number) if number.as_f64() == Some(0.0))
}
