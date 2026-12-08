use std::borrow::Cow;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

use super::{CapabilityError, CapabilityInvocation};
use butler_turn::workspace::{MutationContext, WalkProtection};

pub(super) fn parse(call: &Value) -> Result<Cow<'_, Map<String, Value>>, (&'static str, String)> {
    let raw = ["arguments", "input", "args"]
        .into_iter()
        .find_map(|key| call.get(key).filter(|value| !value.is_null()))
        .unwrap_or(&Value::Null);
    match raw {
        Value::String(string) => match serde_json::from_str::<Value>(string)
            .map_err(|error| ("invalid_arguments_json", error.to_string()))?
        {
            Value::Object(map) => Ok(Cow::Owned(map)),
            _ => Err((
                "invalid_arguments_shape",
                "Tool arguments JSON must decode to an object.".into(),
            )),
        },
        Value::Object(map) => Ok(Cow::Borrowed(map)),
        Value::Null => Ok(Cow::Owned(Map::new())),
        _ => Err((
            "invalid_arguments_shape",
            "Tool arguments must be an object or JSON object string.".into(),
        )),
    }
}

pub(super) fn root(
    input: &CapabilityInvocation<'_>,
    args: &Map<String, Value>,
) -> Result<PathBuf, CapabilityError> {
    if let Some(reference) = input.workspace_reference {
        return reference
            .get()
            .map_err(|error| CapabilityError::caused(error.code(), error));
    }
    if let Some(path) = input.workspace_path
        && !butler_core::public_text::trim_js_whitespace(&path.to_string_lossy()).is_empty()
    {
        return Ok(path.to_path_buf());
    }
    if let Some(path) = args.get("workspace_root").and_then(Value::as_str)
        && !butler_core::public_text::trim_js_whitespace(path).is_empty()
    {
        return Ok(PathBuf::from(path));
    }
    Ok(input.butler_data.to_path_buf())
}

pub(super) fn context(input: &CapabilityInvocation<'_>, root: PathBuf) -> MutationContext {
    let installation_root = input.installation_root.map(Path::to_path_buf);
    MutationContext {
        allowed_folders: input.allowed_folders.to_vec(),
        butler_data: input.butler_data.to_path_buf(),
        root,
        path_form: path_form(input),
        installation_root,
        protected_roots: input.protected_ledger_roots.to_vec(),
    }
}

/// Absolute paths use OS permissions; relative paths resolve against the session workspace.
pub(super) fn path_form(input: &CapabilityInvocation<'_>) -> butler_turn::workspace::PathForm {
    if input.contained {
        butler_turn::workspace::PathForm::Contained
    } else {
        butler_turn::workspace::PathForm::RelativeOrAbsolute
    }
}

pub(super) fn allowed(input: &CapabilityInvocation<'_>, effect: &str) -> bool {
    input
        .allowed_tools_and_effects
        .is_none_or(|items| items.iter().any(|item| item == effect))
}

pub(super) fn scope(path: &str, scopes: Option<&[String]>, root: &Path) -> bool {
    let Some(scopes) = scopes else {
        return true;
    };
    let relative = if Path::new(path).is_absolute() {
        let Ok(relative) = Path::new(path).strip_prefix(root) else {
            return false;
        };
        relative.to_string_lossy().into_owned()
    } else {
        path.into()
    };
    let Some(target) = butler_turn::btcc::task_path(&relative) else {
        return false;
    };
    scopes
        .iter()
        .filter_map(|s| butler_turn::btcc::task_path(s))
        .any(|scope| butler_turn::btcc::task_path_contains(&scope, &target))
}

pub(super) fn sha256(value: Option<&Value>) -> Result<Option<String>, ()> {
    let Some(value) = value else {
        return Ok(None);
    };
    let text = value.as_str().ok_or(())?;
    if text.len() != 64 || !text.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(());
    }
    Ok(Some(text.to_ascii_lowercase()))
}

pub(super) fn start_line(value: Option<&Value>) -> Result<Option<usize>, ()> {
    let Some(value) = value else {
        return Ok(None);
    };
    let number = js_number(value);
    if !number.is_finite()
        || number.fract() != 0.0
        || !(1.0..=9_007_199_254_740_991.0).contains(&number)
    {
        return Err(());
    }
    Ok(Some(butler_core::json::saturating_usize(number)))
}

fn js_number(value: &Value) -> f64 {
    match value {
        Value::Null => 0.0,
        Value::Bool(value) => {
            if *value {
                1.0
            } else {
                0.0
            }
        }
        Value::Number(value) => value.as_f64().unwrap_or(f64::NAN),
        Value::String(value) => parse_number(value),
        Value::Array(values) if values.is_empty() => 0.0,
        Value::Array(values) if values.len() == 1 => {
            if values[0].is_null() {
                0.0
            } else {
                js_number(&values[0])
            }
        }
        _ => f64::NAN,
    }
}

fn parse_number(value: &str) -> f64 {
    let value = butler_core::public_text::trim_js_whitespace(value);
    if value.is_empty() {
        return 0.0;
    }
    if let Some(digits) = value
        .strip_prefix("0x")
        .or_else(|| value.strip_prefix("0X"))
    {
        return u64::from_str_radix(digits, 16).map_or(f64::NAN, |number| number as f64);
    }
    if let Some(digits) = value
        .strip_prefix("0b")
        .or_else(|| value.strip_prefix("0B"))
    {
        return u64::from_str_radix(digits, 2).map_or(f64::NAN, |number| number as f64);
    }
    if let Some(digits) = value
        .strip_prefix("0o")
        .or_else(|| value.strip_prefix("0O"))
    {
        return u64::from_str_radix(digits, 8).map_or(f64::NAN, |number| number as f64);
    }
    value.parse::<f64>().unwrap_or(f64::NAN)
}

/// Contained reads protect the installation at the open/traversal boundary.
pub(super) fn read_protected_roots(input: &CapabilityInvocation<'_>) -> Vec<PathBuf> {
    let mut roots = input.protected_ledger_roots.to_vec();
    if input.contained
        && let Some(root) = input.installation_root
    {
        roots.push(root.to_path_buf());
    }
    roots
}

/// What a listing walk skips: [`read_protected_roots`], credential stores and
/// Butler's data (resolved on the blocking worker).
pub(super) fn walk_protection(input: &CapabilityInvocation<'_>) -> WalkProtection {
    WalkProtection {
        roots: read_protected_roots(input),
        butler_data: input.butler_data.to_path_buf(),
    }
}

pub(super) fn read_context(input: &CapabilityInvocation<'_>, root: PathBuf) -> MutationContext {
    MutationContext {
        allowed_folders: input.allowed_folders.to_vec(),
        butler_data: input.butler_data.to_path_buf(),
        root,
        path_form: path_form(input),
        installation_root: None,
        protected_roots: read_protected_roots(input),
    }
}
