use serde::{Deserialize, Serialize};

fn version() -> u32 {
    1
}

/// The nightly record of one finished chat.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WorkRecord {
    /// The file format version.
    #[serde(default = "version")]
    pub v: u32,
    /// The stable identifier.
    pub id: String,
    /// The local record day.
    pub date: String,
    /// The user request message id.
    pub request: String,
    /// The opaque conversation id.
    pub conversation: String,
    /// What the user requested.
    #[serde(default)]
    pub asked: Option<String>,
    /// How the assistant approached the request.
    #[serde(default)]
    pub how: Option<String>,
    /// Whether a next user message was present.
    pub next_message: String,
    /// Whether the next user message corrected the work.
    #[serde(default)]
    pub next_is_correction: Option<bool>,
    /// The observed failures.
    #[serde(default)]
    pub failures: Vec<WorkFailure>,
    /// The measured work totals.
    pub counts: WorkCounts,
}

/// One observed failure in a chat.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WorkFailure {
    /// What the assistant did.
    pub did: String,
    /// What the evidence showed was needed.
    pub needed: String,
    /// Whether the failure concerns a tool or delivery.
    pub tool_or_delivery: bool,
    /// Whether the user asked for this in future situations.
    pub from_now_on: bool,
    /// The supporting evidence.
    pub evidence: String,
    /// The associated tool call id.
    #[serde(default)]
    pub call_id: Option<String>,
    /// The associated user message id.
    #[serde(default)]
    pub message_id: Option<String>,
    /// The runtime tool name.
    #[serde(default)]
    pub tool: Option<String>,
    /// The runtime error code.
    #[serde(default)]
    pub code: Option<String>,
    /// The coarse kind of tool target.
    #[serde(default)]
    pub target_kind: Option<String>,
    /// The route assigned by the runtime.
    #[serde(default)]
    pub routed: Option<String>,
}

/// Work measured by the runtime.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WorkCounts {
    /// The number of accepted model rounds.
    pub rounds: u64,
    /// The number of tool calls.
    pub tool_calls: u64,
    /// The number of unsuccessful tool calls.
    pub failed_calls: u64,
    /// Elapsed milliseconds.
    pub duration_ms: u64,
}

/// Recurring tool and delivery failures.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FixList {
    /// The file format version.
    #[serde(default = "version")]
    pub v: u32,
    /// The entries in the file.
    #[serde(default)]
    pub items: Vec<FixEntry>,
}

impl Default for FixList {
    fn default() -> Self {
        Self {
            v: version(),
            items: Vec::new(),
        }
    }
}

/// Occurrences of a tool and error code pair.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FixEntry {
    /// The runtime tool name.
    pub tool: String,
    /// The runtime error code.
    #[serde(default)]
    pub code: Option<String>,
    /// The total occurrences.
    pub count: u64,
    /// The first local day recorded.
    pub first: String,
    /// The latest local day recorded.
    pub last: String,
    /// The recorded status.
    pub status: String,
}

/// Recent nightly feedback runs.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CountsFile {
    /// The file format version.
    #[serde(default = "version")]
    pub v: u32,
    /// The retained nightly runs.
    #[serde(default)]
    pub nights: Vec<NightCount>,
}

impl Default for CountsFile {
    fn default() -> Self {
        Self {
            v: version(),
            nights: Vec::new(),
        }
    }
}

/// The outcome and totals of a nightly run.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct NightCount {
    /// The processed local day.
    pub night: String,
    /// The UTC timestamp.
    pub ts: String,
    /// The app version.
    pub version: String,
    /// The recorded status.
    pub status: String,
    /// The number of model calls attempted.
    pub model_calls: u32,
    /// The reported input token total.
    pub input_tokens: u64,
    /// The reported output token total.
    pub output_tokens: u64,
    /// The number of work records written.
    pub records: u32,
    /// The number of new lesson candidates.
    pub candidates: u32,
    /// The number of lessons activated.
    pub activated: u32,
}

/// Stable assignment data for feedback experiments.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Experiment {
    /// The file format version.
    #[serde(default = "version")]
    pub v: u32,
    /// The seed used for arm assignment.
    pub seed: String,
    /// The experiment start timestamp.
    pub started: String,
}

/// Lessons and the work cursor for one scope.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LessonFile {
    /// The file format version.
    #[serde(default = "version")]
    pub v: u32,
    /// The scope key.
    pub scope: String,
    /// The latest processed work record day.
    #[serde(default)]
    pub through: Option<String>,
    /// The entries in the file.
    #[serde(default)]
    pub items: Vec<Lesson>,
}

impl Default for LessonFile {
    fn default() -> Self {
        Self {
            v: version(),
            scope: String::new(),
            through: None,
            items: Vec::new(),
        }
    }
}

/// A checkable action derived from feedback.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Lesson {
    /// The stable identifier.
    pub id: String,
    /// The scope key.
    pub scope: String,
    /// The source branch of the lesson.
    pub branch: String,
    /// The situation in which the lesson applies.
    pub when: String,
    /// The action to take.
    #[serde(rename = "do")]
    pub action: String,
    /// A supporting example.
    pub example: String,
    /// The lesson lifecycle state.
    pub state: String,
    /// The runtime delivery arm.
    #[serde(default)]
    pub arm: Option<String>,
    /// Whether the user asked for this in future situations.
    pub from_now_on: bool,
    /// The running count of supported situations.
    pub situations: u32,
    /// The supporting evidence.
    #[serde(default)]
    pub evidence: Vec<Evidence>,
    /// The creation timestamp.
    pub created: String,
    /// The last update timestamp.
    pub updated: String,
    /// The most recent support timestamp.
    pub last_supported: String,
    /// The reason for retirement.
    #[serde(default)]
    pub retired_reason: Option<String>,
    /// The UTC timestamp of the announcement.
    #[serde(default)]
    pub announced: Option<String>,
}

/// The latest weekly announcement of newly active lessons.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct LessonDigest {
    /// The file format version.
    #[serde(default = "version")]
    pub v: u32,
    /// ISO week of the announcement, e.g. `2026-W49`.
    pub week: String,
    /// The `do` line of each announced lesson.
    pub items: Vec<String>,
}

/// A reference to a failure supporting a lesson.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Evidence {
    /// The source work record id.
    pub record: String,
    /// The index in the source record.
    pub line: usize,
    /// The associated tool call id.
    #[serde(default)]
    pub call_id: Option<String>,
    /// The associated user message id.
    #[serde(default)]
    pub message_id: Option<String>,
    /// The evidence or event kind.
    pub kind: String,
    /// The local record day.
    pub date: String,
    /// The opaque conversation id.
    pub conversation: String,
}

/// A change in a lesson’s history.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LessonEvent {
    /// The file format version.
    #[serde(default = "version")]
    pub v: u32,
    /// The UTC timestamp.
    pub ts: String,
    /// The lesson id.
    pub lesson: String,
    /// The evidence or event kind.
    #[serde(rename = "type")]
    pub kind: String,
    /// The runtime delivery arm.
    #[serde(default)]
    pub arm: Option<String>,
    /// Who initiated the event.
    pub actor: String,
}
