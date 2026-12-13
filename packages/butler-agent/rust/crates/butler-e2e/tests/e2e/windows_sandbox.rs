//! MXC acceptance matrix, executed by the pinned Medium-IL desktop bundle.
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "E2E assertions")]
// Explicit build-only boundary in the actual row, before any contained launch.
macro_rules! setup_complete {
    ($fixture:expr) => {
        if super::setup_only() {
            $fixture.check_setup()?;
            return Ok(());
        }
    };
}
mod allowed_folders;
mod boundaries;
mod bundle;
mod contained_reads;
mod folder_grants;
mod language;
mod latency;
mod ledger;
mod phase_profile;
mod preparation;
mod project_boundaries;
mod project_write;
mod sandbox_first;
mod setting;
mod tools;
use butler_e2e::e2e::{HarnessError, scenario::Setup};
use butler_platform::command_sandbox::{self, Invocation};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    process::{Command, Output},
};

pub(super) fn toolchain_roots() -> Option<command_sandbox::ToolchainRoots> {
    butler_platform::account_dirs::account_dirs().map(|dirs| command_sandbox::ToolchainRoots {
        home: dirs.home,
        app_data: dirs.app_data,
        local_app_data: dirs.local_app_data,
    })
}

fn desktop() -> bool {
    !command_sandbox::POSIX_SHELL
        && (std::env::var("BUTLER_E2E_WINDOWS_SANDBOX_DESKTOP").as_deref() == Ok("1")
            || setup_only())
}
pub(super) fn setup_only() -> bool {
    std::env::var("BUTLER_E2E_SETUP_ONLY").as_deref() == Ok("1")
}

pub(super) async fn finish_setup(
    mut scenario: butler_e2e::e2e::scenario::Scenario,
) -> Result<(), HarnessError> {
    scenario.agent.terminate().await?;
    scenario.finish().await?;
    eprintln!("BUNDLE_SETUP_COMPLETE");
    Ok(())
}
struct Fixture {
    setup: Setup,
    root: PathBuf,
    env: HashMap<String, String>,
    scratch: [PathBuf; 3],
}
impl Fixture {
    fn new(row: &str) -> Result<Self, HarnessError> {
        let setup = Setup::new(row)?;
        let home = &setup.sandbox.home;
        let root = home.join("projects/프로젝트 Project");
        let scratch = [
            setup.sandbox.data.join("tmp/project-write"),
            setup.sandbox.data.join("cache/project-write"),
            setup.sandbox.data.join("artifacts/generated"),
        ];
        for dir in [&root, &home.join("roaming"), &home.join("local")] {
            std::fs::create_dir_all(dir)?;
        }
        let mut env: HashMap<String, String> = std::env::vars()
            .map(|(key, value)| (key.to_ascii_uppercase(), value))
            .collect();
        for (key, path) in [
            ("HOME", home.clone()),
            ("USERPROFILE", home.clone()),
            ("APPDATA", home.join("roaming")),
            ("LOCALAPPDATA", home.join("local")),
            ("BUTLER_DATA", setup.sandbox.data.clone()),
        ] {
            env.insert(key.into(), path.display().to_string());
        }
        env.insert("BUTLER_COMMAND_TIMEOUT_MS".into(), "30000".into());
        Ok(Self {
            setup,
            root,
            env,
            scratch,
        })
    }
    fn check_setup(self) -> Result<(), HarnessError> {
        let invocation = self.prepare("cmd /c echo complete");
        assert!(Path::new(&invocation.program).is_file());
        let policy: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&invocation.arguments[1])?)?;
        assert!(policy["request"].is_object());
        command_sandbox::cleanup_prepared_invocation(&invocation)?;
        drop(invocation);
        self.finish();
        eprintln!("BUNDLE_SETUP_COMPLETE");
        Ok(())
    }
    fn prepare(&self, script: &str) -> Invocation {
        let secrets = command_sandbox::discover_project_secrets(&self.root).unwrap();
        command_sandbox::windows_prepare_project_write(
            script,
            &self.env,
            &self.root,
            &self
                .scratch
                .iter()
                .map(PathBuf::as_path)
                .collect::<Vec<_>>(),
            &secrets.iter().map(PathBuf::as_path).collect::<Vec<_>>(),
            toolchain_roots().as_ref(),
        )
        .unwrap()
    }
    fn launch(&self, invocation: &Invocation) -> Output {
        let mut command = Command::new(&invocation.program);
        command_sandbox::add_arguments(&mut command, invocation);
        command
            .current_dir(&self.root)
            .envs(&self.env)
            .output()
            .unwrap()
    }
    fn run(&self, script: &str) -> Output {
        self.launch(&self.prepare(script))
    }
    fn pass(&self, script: &str) -> Output {
        let output = self.run(script);
        assert!(output.status.success(), "{script}: {output:?}");
        output
    }
    fn deny(&self, script: &str) -> Output {
        let output = self.run(script);
        assert!(
            !output.status.success(),
            "escape succeeded: {script}: {output:?}"
        );
        assert_boundary(script, &output);
        output
    }
    fn finish(mut self) {
        self.setup.sandbox.mark_success();
    }
}
fn assert_boundary(_script: &str, output: &Output) {
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        ![
            "command_observation_isolation_unavailable",
            "PowerShell language policy blocks this operation",
            "ConstrainedLanguage",
            command_sandbox::EXECUTION_FAILURE_MARKER,
            command_sandbox::EXECUTION_TIMEOUT_MARKER,
        ]
        .iter()
        .any(|marker| stderr.contains(marker)),
        "helper failure or timeout does not prove a boundary: {output:?}"
    );
}
fn quote(path: &Path) -> String {
    format!("'{}'", path.display().to_string().replace('\'', "''"))
}
