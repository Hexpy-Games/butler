//! Fail-closed MXC 1.0.0 policy construction, with physical-path grants.
use super::{WinPath, command_line::command_line, environment, toolchain::Toolchain};
use crate::command_sandbox::Invocation;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};

/// Writable scratch roots below the Butler data root.
pub const SCRATCH: [&str; 3] = [
    "tmp\\project-write",
    "cache\\project-write",
    "artifacts\\generated",
];

/// Inputs collected off async workers before running a contained command.
pub struct Plan {
    /// Physical admitted project root.
    pub project: WinPath,
    /// Other admitted writable folder roots.
    pub extra: Vec<WinPath>,
    /// Physical Butler data root.
    pub data: WinPath,
    /// Sanitized host environment, before profile redirection.
    pub host_environment: BTreeMap<String, String>,
    /// Vetted toolchain grants and search paths.
    pub tools: Toolchain,
    /// Shared pre-run inventory of every secret entry.
    pub secrets: Vec<WinPath>,
    /// Existing credential roots, resolved by host discovery before redirection.
    pub credentials: Vec<WinPath>,
    /// Exact attachment files of the command's conversation, read-only.
    pub attachments: Vec<WinPath>,
    /// Observation: project and extra roots become read grants; only the command temp is writable.
    pub read_only: bool,
}
impl Plan {
    /// The only writable exceptions below the Butler data root.
    pub fn scratch(&self) -> Result<Vec<WinPath>, &'static str> {
        SCRATCH.iter().map(|name| self.data.join(name)).collect()
    }
    /// (writable, read-only) roots for this plan's mode; `scratch[0]` is the command temp.
    /// An observation writes only that temp, removed after the run.
    fn grant_roots(&self, scratch: &[WinPath]) -> (Vec<WinPath>, Vec<WinPath>) {
        let roots: Vec<_> = std::iter::once(&self.project)
            .chain(&self.extra)
            .cloned()
            .collect();
        if self.read_only {
            (scratch.iter().take(1).cloned().collect(), roots)
        } else {
            (
                roots.into_iter().chain(scratch.iter().cloned()).collect(),
                Vec::new(),
            )
        }
    }
    /// Builds a request; command cwd is the helper-owned subst root.
    pub fn build(
        &self,
        invocation: &Invocation,
        drive: char,
        timeout_ms: u32,
        command_scratch: &WinPath,
    ) -> Result<Value, &'static str> {
        if !('D'..='Z').contains(&drive.to_ascii_uppercase()) {
            return Err("invalid project drive");
        }
        // Short commands retain the timer coercion used by the command owner.
        let timeout = timeout_ms.saturating_sub(500).max(1);
        let mut scratch = self.scratch()?;
        let temporary = scratch.first_mut().ok_or("scratch root missing")?;
        if command_scratch == temporary || !command_scratch.is_within(temporary) {
            return Err("invalid command scratch");
        }
        *temporary = command_scratch.clone();
        let cwd = WinPath::new(&format!("{drive}:\\"))?;
        let mut env = environment::build(
            &self.host_environment,
            scratch.first().ok_or("scratch root missing")?,
            &self.tools,
            &cwd,
        )?;
        if let Some(shell) = &invocation.shell_program {
            if shell.contains(['\0', '"', '\r', '\n']) {
                return Err("invalid shell program");
            }
            env.insert("BUTLER_COMMAND_SHELL".into(), shell.clone());
            if let Some(script) = &invocation.shell_script {
                env.insert("BUTLER_COMMAND_SCRIPT".into(), script.clone());
            }
        }
        let system = WinPath::new(
            environment::get(&self.host_environment, "SYSTEMROOT").ok_or("SYSTEMROOT required")?,
        )?;
        let (write, mut read) = self.grant_roots(&scratch);
        read.extend(self.tools.readonly.clone());
        read.push(system);
        let mut deny = self.credentials.clone();
        deny.extend(self.tools.denied.clone());
        deny.push(self.project.join(".project-ledger")?);
        for secret in &self.secrets {
            if !secret.is_within(&self.project)
                && !self.extra.iter().any(|root| secret.is_within(root))
            {
                return Err("secret outside project");
            }
            deny.push(secret.clone());
        }
        let all_read = [read.as_slice(), &self.attachments].concat();
        self.validate(&write, &all_read, &deny, &scratch)?;
        // An attachment never lies below another grant, and the reduction is quadratic.
        let mut read = minimal_read_grants(&read, &write, &deny);
        read.extend_from_slice(&self.attachments);
        let env: Vec<_> = env
            .iter()
            .map(|(key, value)| format!("{key}={value}"))
            .collect();
        Ok(json!({
            "version":"1.0.0", "containment":"processcontainer",
            "fallback":{"allowDaclMutation":false},
            "lifecycle":{"destroyOnExit":true,"preservePolicy":false},
            "telemetry":{"enabled":false}, "ui":{"disable":false,"clipboard":"none","injection":false},
            "network":{"ingress":{"default":"allow","hostLoopback":"allow"},"egress":{"default":"allow"}},
            "process":{"commandLine":command_line(invocation)?,"cwd":cwd,"env":env,"inheritDefaultEnv":false,"timeout":timeout},
            "filesystem":{"readwritePaths":write,"readonlyPaths":read,"deniedPaths":deny}
        }))
    }
    fn validate(
        &self,
        write: &[WinPath],
        read: &[WinPath],
        denied: &[WinPath],
        scratch: &[WinPath],
    ) -> Result<(), &'static str> {
        let protected = protected_roots(&self.host_environment, &self.data)?;
        // A general chat folder lies strictly inside the data root and is a real project.
        let chat_project = self.project != self.data && self.project.is_within(&self.data);
        for grant in write.iter().chain(read) {
            if std::iter::once(&self.project)
                .chain(&self.extra)
                .any(|root| root.is_within(grant) && grant != root)
            {
                return Err("project ancestor grant");
            }
            root_refusal(grant, &protected)?;
            if grant.is_within(&self.data)
                && !scratch.contains(grant)
                && !(chat_project && grant == &self.project)
                && (!self.attachments.contains(grant) || write.contains(grant))
            {
                return Err("non-scratch data grant");
            }
            if denied.iter().any(|root| grant.is_within(root)) && !scratch.contains(grant) {
                return Err("grant below denied path");
            }
            // The design explicitly keeps CARGO_HOME read-only with literal
            // credential denials. That narrow exception never permits writes.
            if self.credentials.iter().any(|root| root.is_within(grant))
                && (write.contains(grant) || !self.readonly_cargo_home(grant)?)
            {
                return Err("credential ancestor grant");
            }
        }
        Ok(())
    }
    fn readonly_cargo_home(&self, grant: &WinPath) -> Result<bool, &'static str> {
        let cargo = if let Some(home) = environment::get(&self.host_environment, "CARGO_HOME") {
            WinPath::new(home)?
        } else {
            WinPath::new(
                environment::get(&self.host_environment, "USERPROFILE")
                    .ok_or("USERPROFILE required")?,
            )?
            .join(".cargo")?
        };
        Ok(grant == &cargo && self.tools.readonly.contains(grant))
    }
}

/// The data root and the profile folders: no grant may contain them.
fn protected_roots(
    host_environment: &BTreeMap<String, String>,
    data: &WinPath,
) -> Result<Vec<WinPath>, &'static str> {
    let mut protected = vec![data.clone()];
    for key in ["USERPROFILE", "APPDATA", "LOCALAPPDATA"] {
        protected.push(WinPath::new(
            environment::get(host_environment, key).ok_or("profile environment required")?,
        )?);
    }
    Ok(protected)
}

/// Grants MXC refuses whatever the plan: a drive root, or an ancestor of the
/// data root or a profile folder (MXC changes the DACLs of the granted tree).
fn root_refusal(grant: &WinPath, protected: &[WinPath]) -> Result<(), &'static str> {
    if grant.is_drive_root() {
        return Err("drive root grant");
    }
    if protected.iter().any(|root| root.is_within(grant)) {
        return Err("profile or data root grant");
    }
    Ok(())
}

/// Whether one more folder can be granted to the container: the root checks
/// of [`Plan::build`]'s validation, and not inside the data root. MXC grants
/// by changing the DACLs of the granted tree.
pub fn extra_grantable(path: &std::path::Path, environment: &HashMap<String, String>) -> bool {
    root_grantable(path, environment)
        && environment
            .iter()
            .filter(|(key, _)| key.eq_ignore_ascii_case("BUTLER_DATA"))
            .last()
            .is_some_and(|(_, data)| {
                matches!(
                    (WinPath::new(&path.to_string_lossy()), WinPath::new(data)),
                    (Ok(grant), Ok(data)) if !grant.is_within(&data)
                )
            })
}

/// Whether MXC can hold `path` as a project or allowed root: an expressible
/// drive path that is not a drive root and contains no profile or data root.
pub fn root_grantable(path: &std::path::Path, environment: &HashMap<String, String>) -> bool {
    let environment: BTreeMap<_, _> = environment
        .iter()
        .map(|(key, value)| (key.to_ascii_uppercase(), value.clone()))
        .collect();
    let (Ok(grant), Some(Ok(data))) = (
        WinPath::new(&path.to_string_lossy()),
        environment::get(&environment, "BUTLER_DATA").map(WinPath::new),
    ) else {
        return false;
    };
    protected_roots(&environment, &data)
        .and_then(|protected| root_refusal(&grant, &protected))
        .is_ok()
}

// A descendant read rule adds nothing when an ancestor already grants reads,
// unless an intervening write or deny rule changes the inherited permission.
// Validate all input grants first: simplification must never hide a rejection.
fn minimal_read_grants(read: &[WinPath], write: &[WinPath], deny: &[WinPath]) -> Vec<WinPath> {
    read.iter()
        .enumerate()
        .filter(|(index, child)| {
            !read.iter().enumerate().any(|(other, ancestor)| {
                if ancestor == *child {
                    return other < *index;
                }
                child.is_within(ancestor)
                    && !write
                        .iter()
                        .chain(deny)
                        .any(|barrier| barrier.is_within(ancestor) && child.is_within(barrier))
            })
        })
        .map(|(_, path)| path.clone())
        .collect()
}
