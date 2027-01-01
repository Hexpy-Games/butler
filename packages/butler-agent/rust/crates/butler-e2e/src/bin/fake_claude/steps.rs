//! The steps a fake claude script is made of.

use std::path::PathBuf;

use serde::Deserialize;
use serde_json::Value;

#[derive(Clone, Deserialize)]
pub(super) struct HookStep {
    pub tool_name: String,
    pub tool_input: Value,
}

#[derive(Clone, Deserialize)]
pub(super) struct CallStep {
    pub name: String,
    pub arguments: Value,
}

/// A tool the CLI runs itself.
#[derive(Clone, Deserialize)]
pub(super) struct BuiltinStep {
    pub name: String,
    pub input: Value,
    #[serde(default)]
    pub result: String,
    /// Runs as a CLI whose hook did not.
    #[serde(default)]
    pub ignore_hook: bool,
}

#[derive(Clone, Deserialize)]
#[serde(untagged)]
pub(super) enum Step {
    Stream {
        stream: super::stream::StreamStep,
    },
    Call {
        call: CallStep,
    },
    /// Several calls of one model reply, under one message id.
    Reply {
        reply: Vec<CallStep>,
    },
    Builtin {
        builtin: BuiltinStep,
    },
    Hook {
        hook: HookStep,
    },
    Say {
        say: String,
    },
    List {
        list: bool,
    },
    Fail {
        fail: String,
    },
    Notice {
        notice: String,
    },
    /// The turn stops here until this file exists.
    Wait {
        wait_for: PathBuf,
    },
    /// The process stays after its result until this file exists.
    Linger {
        linger_until: PathBuf,
    },
}

/// A new model reply's id.
pub(super) fn message_id() -> String {
    format!("msg_{}", uuid::Uuid::new_v4().simple())
}
