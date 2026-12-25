//! INS-02 — the CLI-installed Agent: `butler install`, `update --apply`,
//! `rollback`, `versions`, `service install|uninstall|status` and
//! `uninstall`, driven the way a user drives them, in a sandbox with its own
//! `HOME`, `BUTLER_AGENT_HOME` and `BUTLER_DATA`.
//!
//! Login-start is registered with `--files-only` here: launchd and systemd
//! belong to the user, not to the sandbox `HOME`, so the scenarios generate
//! and check the definition and never ask the real service manager to load
//! it.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test assertions"
)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use butler_e2e::e2e::HarnessError;
use butler_e2e::e2e::agent::{CliOutput, Launch};
use butler_e2e::e2e::install_fixture::{
    Archive, build_archive, release_platform, write_update_manifest,
};
use butler_e2e::e2e::sandbox::Sandbox;
use butler_e2e::e2e::stop_intent::{StopOnDrop, instance_record, read_intent};
use butler_platform::{
    command_launcher::{self, Ownership},
    install_link,
    launcher::AGENT_BINARY,
    process_names::{self, Role},
    service_registration::{Manager, manager},
};
use serde_json::Value;

/// A sandboxed user: their home, Agent home and data folder, plus the dev
/// binary that performs the first install.
struct World {
    sandbox: Sandbox,
    launch: Launch,
    agent_home: PathBuf,
    fixtures: PathBuf,
}

impl World {
    fn new(id: &str) -> Result<Self, HarnessError> {
        let sandbox = Sandbox::new(id)?;
        let mut launch = Launch::new(&sandbox)?;
        // Started from the command line, the service keeps its own token.
        launch.use_data_folder_token();
        let agent_home = sandbox.root.join("agent home (test)");
        launch.set_env("BUTLER_AGENT_HOME", agent_home.display().to_string());
        let path = std::env::join_paths([
            sandbox.home.join(".local/bin").as_path(),
            Path::new("/usr/bin"),
            Path::new("/bin"),
            Path::new("/usr/sbin"),
            Path::new("/sbin"),
        ])
        .map_err(|error| butler_e2e::e2e::harness_error(error.to_string()))?;
        launch.set_env("PATH", path.to_string_lossy());
        let fixtures = sandbox.root.join("fixtures");
        Ok(Self {
            sandbox,
            launch,
            agent_home,
            fixtures,
        })
    }

    /// Both version archives, built from the complete binary under test.
    fn archives(&self) -> Result<[Archive; 2], HarnessError> {
        let (binary, resources) = (&self.sandbox.binary, &self.sandbox.resources);
        let build = |version| build_archive(&self.fixtures, version, binary, resources);
        Ok([build("0.0.1")?, build("0.0.2")?])
    }

    /// Offers `archives` to `butler update`.
    fn offer(&mut self, archives: &[(Option<String>, &Archive)]) -> Result<(), HarnessError> {
        let manifest = self.fixtures.join("agent-update-manifest.json");
        write_update_manifest(&manifest, archives)?;
        self.launch
            .set_env("BUTLER_UPDATE_MANIFEST", manifest.display().to_string());
        Ok(())
    }

    fn launcher(&self) -> PathBuf {
        let name = command_launcher::data_file_name();
        let unix = (name == "butler").then_some(".local/bin");
        let dir = unix.unwrap_or("AppData/Local/Butler/bin");
        self.sandbox.home.join(dir).join(name)
    }

    /// `butler-agent <args>` from the dev sandbox installation.
    fn dev(&self, args: &[&str]) -> Result<CliOutput, HarnessError> {
        run(self.launch.command().args(args))
    }

    /// `butler <args>` through the user's launcher.
    fn butler(&self, args: &[&str]) -> Result<CliOutput, HarnessError> {
        run(self.launch.env_command(&self.launcher()).args(args))
    }

    fn pointer(&self, name: &str) -> Option<String> {
        install_link::read(&self.agent_home, name).ok().flatten()
    }

    fn record(&self) -> Option<Value> {
        instance_record(&self.sandbox.data)
    }

    /// Stops the service if a failed assertion leaves it running.
    fn stop_on_drop(&self) -> StopOnDrop {
        StopOnDrop(self.launch.clone())
    }
}

fn run(command: &mut std::process::Command) -> Result<CliOutput, HarnessError> {
    let output = command.stdin(Stdio::null()).output()?;
    Ok(CliOutput {
        code: output.status.code(),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    })
}

fn ok(output: &CliOutput) -> Result<Value, HarnessError> {
    assert_eq!(
        output.code,
        Some(0),
        "exit {:?}\nstdout: {}\nstderr: {}",
        output.code,
        output.stdout,
        output.stderr
    );
    let value = output.json()?;
    assert_eq!(value["ok"], true, "{value}");
    Ok(value)
}

/// The error code of a failed `--json` command.
fn failed(output: &CliOutput) -> Result<String, HarnessError> {
    assert_ne!(
        output.code,
        Some(0),
        "expected a failure: {}",
        output.stdout
    );
    let value = output.json()?;
    assert_eq!(value["ok"], false, "{value}");
    Ok(value["error"]["code"]
        .as_str()
        .unwrap_or_default()
        .to_owned())
}

async fn ready_record(world: &World) -> Value {
    butler_e2e::e2e::readiness::wait_launch_ready(&world.launch, Duration::from_secs(60))
        .await
        .unwrap()
}

fn runs_from(record: &Value, dir: &str) -> bool {
    let executable = Path::new(record["executable"].as_str().unwrap_or_default());
    executable
        .parent()
        .is_some_and(|parent| parent.ends_with(dir))
}

fn assert_role_links(home: &Path, dir: &str) -> Result<(), HarnessError> {
    let binary = home.join(dir).join(AGENT_BINARY);
    for role in [Role::Memory, Role::Restart, Role::Update] {
        let alias = process_names::executable(&binary, role)?;
        assert_ne!(alias, binary, "{} alias missing from {dir}", role.name());
    }
    Ok(())
}

/// INS-02 — install, run, update, roll back, register login-start, uninstall.
#[tokio::test]
async fn ins_02_install_update_rollback_uninstall() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let mut world = World::new("INS-02")?;
    let _stop = world.stop_on_drop();
    let [v1, v2] = world.archives()?;
    world.offer(&[(Some(release_platform()), &v2)])?;

    // install --from: a version dir, `current`, and the launcher.
    let installed = ok(&world.dev(&[
        "install",
        "--from",
        &v1.path.display().to_string(),
        "--sha256",
        &v1.sha256,
        "--json",
    ])?)?;
    assert_eq!(installed["data"]["dir"], v1.dir.as_str(), "{installed}");
    assert_eq!(world.pointer("current").as_deref(), Some(v1.dir.as_str()));
    assert_role_links(&world.agent_home, &v1.dir)?;
    let launcher = world.launcher();
    let owner = command_launcher::data_ownership(&launcher)?;
    assert_eq!(owner, Some(Ownership::Ours));
    let current = install_link::launcher_root(&world.agent_home, "current")?;
    let program = command_launcher::data_program(&launcher);
    assert_eq!(program, Some(current.join(AGENT_BINARY)));

    // version, from the installed layout.
    let version = ok(&world.butler(&["version", "--json"])?)?;
    assert_eq!(version["data"]["version"], "0.0.1", "{version}");
    assert_eq!(version["data"]["availability"], "installed_manifest");
    let human = world.butler(&["version"])?;
    assert_eq!(human.stdout.trim(), "Butler native 0.0.1");

    // start: the service runs from the installed version.
    ok(&world.butler(&["start", "--json"])?)?;
    let first = ready_record(&world).await;
    assert!(runs_from(&first, &v1.dir), "{first}");

    // update --apply: the service restarts once, on the new version.
    let dry = ok(&world.butler(&["update", "--dry-run", "--json"])?)?;
    assert_eq!(dry["data"]["update_available"], true, "{dry}");
    assert_eq!(world.pointer("current").as_deref(), Some(v1.dir.as_str()));
    let refused = world.butler(&["update", "--apply", "--json"])?;
    assert_eq!(failed(&refused)?, "confirmation_required");
    let updated = ok(&world.butler(&["update", "--apply", "--yes", "--json"])?)?;
    assert_eq!(
        updated["data"]["activation_status"], "activated",
        "{updated}"
    );
    assert_eq!(updated["data"]["service"]["restarted"], true, "{updated}");
    assert_eq!(world.pointer("current").as_deref(), Some(v2.dir.as_str()));
    assert_eq!(world.pointer("previous").as_deref(), Some(v1.dir.as_str()));
    assert_role_links(&world.agent_home, &v2.dir)?;
    let second = ready_record(&world).await;
    assert!(runs_from(&second, &v2.dir), "{second}");
    assert_ne!(
        second["nonce"], first["nonce"],
        "the service did not restart"
    );
    assert!(
        read_intent(&world.sandbox.data).is_none(),
        "stop intent left over"
    );
    // No unintended restart follows: the instance stays the same.
    std::thread::sleep(Duration::from_secs(3));
    let settled = ready_record(&world).await;
    assert_eq!(
        settled["nonce"], second["nonce"],
        "the service restarted again"
    );
    assert_eq!(settled["pid"], second["pid"]);
    assert!(
        fs::read_dir(world.sandbox.data.join("updates/artifacts"))
            .map_or(true, |mut entries| entries.next().is_none()),
        "the staged archive was kept after it was installed"
    );
    let latest = ok(&world.butler(&["update", "--check", "--json"])?)?;
    assert_eq!(latest["data"]["update_available"], false, "{latest}");

    assert!(world.agent_home.join(&v1.dir).is_dir());
    assert!(world.agent_home.join(&v2.dir).is_dir());

    // rollback: back on the first version, the service restarted onto it.
    assert_eq!(
        failed(&world.butler(&["rollback", "--json"])?)?,
        "confirmation_required"
    );
    let rolled = ok(&world.butler(&["rollback", "--yes", "--json"])?)?;
    assert_eq!(rolled["data"]["service"]["restarted"], true, "{rolled}");
    assert_eq!(world.pointer("current").as_deref(), Some(v1.dir.as_str()));
    assert_role_links(&world.agent_home, &v1.dir)?;
    let third = ready_record(&world).await;
    assert!(runs_from(&third, &v1.dir), "{third}");
    let version = ok(&world.butler(&["version", "--json"])?)?;
    assert_eq!(version["data"]["version"], "0.0.1");

    // Task Scheduler belongs to the user and ignores the sandbox.
    let login_start = manager() != Manager::TaskScheduler;
    if login_start {
        login_start_registration(&world)?;
    }

    // uninstall keeps the data folder unless told to purge it.
    let unsafe_purge = world.butler(&[
        "uninstall",
        "--purge-data",
        "--yes",
        "--data",
        &world.sandbox.home.display().to_string(),
        "--json",
    ])?;
    assert_eq!(failed(&unsafe_purge)?, "unsafe_path");
    assert!(world.sandbox.home.is_dir());
    assert_eq!(
        failed(&world.butler(&["uninstall", "--json"])?)?,
        "confirmation_required"
    );
    let removed = ok(&world.butler(&[
        "uninstall",
        "--keep-data",
        "--yes",
        "--files-only",
        "--json",
    ])?)?;
    assert_eq!(removed["data"]["serviceStopped"], true, "{removed}");
    if login_start {
        assert_eq!(removed["data"]["loginStart"]["state"], "removed");
    }
    assert_eq!(
        removed["data"]["launchers"]["command"], "removed",
        "{removed}"
    );
    assert!(!world.agent_home.exists(), "the Agent home is still there");
    assert!(!world.launcher().exists(), "the launcher is still there");
    assert!(world.record().is_none(), "the service is still recorded");
    assert!(
        world.sandbox.data.join("config").is_dir(),
        "data was removed"
    );

    // --purge-data requires terminal confirmation after an install.
    ok(&world.dev(&[
        "install",
        "--from",
        &v1.path.display().to_string(),
        "--no-restart",
        "--json",
    ])?)?;
    assert_eq!(
        failed(&world.butler(&["uninstall", "--purge-data", "--yes", "--json"])?)?,
        "confirmation_required"
    );
    assert!(world.sandbox.data.exists());
    world.sandbox.mark_success();
    Ok(())
}

/// INS-03 — package-owned command launchers are preserved by CLI updates and uninstall.
#[tokio::test]
async fn ins_03_package_launcher_is_foreign_to_cli_update_and_uninstall() -> Result<(), HarnessError>
{
    butler_e2e::gate!();
    let mut world = World::new("INS-03-PACKAGE-LAUNCHER")?;
    world.launch.set_env(
        "BUTLER_BIN_DIR",
        world.sandbox.home.join(".local/bin").display().to_string(),
    );
    let [v1, v2] = world.archives()?;
    world.offer(&[(Some(release_platform()), &v2)])?;

    ok(&world.dev(&[
        "install",
        "--from",
        &v1.path.display().to_string(),
        "--sha256",
        &v1.sha256,
        "--no-restart",
        "--json",
    ])?)?;
    let native_launcher = fs::read_to_string(world.launcher())?;
    let package_launcher = native_launcher.replacen(
        "# butler-native-launcher v1",
        "# butler-package-launcher v1",
        1,
    );
    assert_ne!(
        package_launcher, native_launcher,
        "native marker was missing"
    );
    fs::write(world.launcher(), &package_launcher)?;

    let updated = ok(&world.butler(&["update", "--apply", "--yes", "--json"])?)?;
    assert_eq!(
        updated["data"]["launchers"]["command"]["state"], "kept-foreign",
        "{updated}"
    );
    assert_eq!(fs::read_to_string(world.launcher())?, package_launcher);

    let removed = ok(&world.butler(&[
        "uninstall",
        "--keep-data",
        "--yes",
        "--files-only",
        "--json",
    ])?)?;
    assert_eq!(
        removed["data"]["launchers"]["command"], "kept-foreign",
        "{removed}"
    );
    assert_eq!(fs::read_to_string(world.launcher())?, package_launcher);
    assert!(!world.agent_home.exists(), "the Agent home is still there");
    world.sandbox.mark_success();
    Ok(())
}

/// `service install | status | uninstall` write, report and remove the
/// login-start definition, and run nothing.
fn login_start_registration(world: &World) -> Result<(), HarnessError> {
    let installed = ok(&world.butler(&["startup", "enable", "--files-only", "--json"])?)?;
    let definition = PathBuf::from(installed["data"]["definition"].as_str().unwrap());
    assert!(
        definition.starts_with(&world.sandbox.home),
        "the definition was written outside the sandbox home: {}",
        definition.display()
    );
    let text = fs::read_to_string(&definition)?;
    let program = format!("{}/current/butler-agent", world.agent_home.display());
    assert!(text.contains(&program), "{text}");
    assert!(text.contains("--if-absent"), "{text}");
    match manager() {
        Manager::Launchd => {
            assert!(text.contains("com.hexpy.butler.agent"), "{text}");
            assert!(text.contains("<key>SuccessfulExit</key>"), "{text}");
        }
        Manager::SystemdUser => assert!(text.contains("Restart=on-failure"), "{text}"),
        Manager::TaskScheduler => {}
    }
    let status = ok(&world.butler(&["startup", "status", "--json"])?)?;
    assert_eq!(status["data"]["registered"], true, "{status}");
    let alias = ok(&world.butler(&["service", "status", "--json"])?)?;
    assert_eq!(alias["data"], status["data"]);
    ok(&world.butler(&["startup", "disable", "--files-only", "--json"])?)?;
    assert!(!definition.exists(), "the definition survived uninstall");
    let status = ok(&world.butler(&["startup", "status", "--json"])?)?;
    assert_eq!(status["data"]["registered"], false, "{status}");
    // Registered again, it is the installation's to remove at uninstall.
    ok(&world.butler(&["startup", "enable", "--files-only", "--json"])?)?;
    assert!(definition.exists());
    Ok(())
}

/// INS-08 — a service the App supervises comes back up on the new version:
/// `update --apply` restarts it with the stop-intent `restart` (the App
/// starts the replacement), and the App, which launches `AGENT_HOME/current`
/// each time, gets the version just activated.
#[tokio::test]
async fn ins_08_update_restarts_an_app_supervised_service_on_the_new_version()
-> Result<(), HarnessError> {
    butler_e2e::gate!();
    let mut world = World::new("INS-08")?;
    let _stop = world.stop_on_drop();
    let [v1, v2] = world.archives()?;
    world.offer(&[(Some(release_platform()), &v2)])?;
    ok(&world.dev(&[
        "install",
        "--from",
        &v1.path.display().to_string(),
        "--json",
    ])?)?;

    // The App: it launches whatever `current` names, at every launch.
    let current = world.agent_home.join("current");
    let mut app = Launch::new(&world.sandbox)?;
    for (key, value) in &world.launch.env {
        if matches!(
            key.as_str(),
            "BUTLER_AGENT_HOME" | "PATH" | "BUTLER_UPDATE_MANIFEST"
        ) {
            app.set_env(key, value.clone());
        }
    }
    app.binary = current.join("butler-agent");
    app.install = current.clone();
    app.resources = current.join("resources");
    app.use_app_supervisor()?;
    let (mut agent, _gateway) = butler_e2e::e2e::agent::Agent::start(app.clone()).await?;
    let first = ready_record(&world).await;
    assert!(runs_from(&first, &v1.dir), "{first}");
    assert_eq!(first["app_supervised"], true, "{first}");

    let mut command = app.env_command(&world.launcher());
    command.args(["update", "--apply", "--yes", "--json"]);
    let output = agent.command_reaping(command, || {}).await?;
    let updated = ok(&CliOutput {
        code: output.code,
        stdout: output.stdout,
        stderr: output.stderr,
    })?;
    assert_eq!(updated["data"]["service"]["restarted"], true, "{updated}");
    let second = ready_record(&world).await;
    assert!(runs_from(&second, &v2.dir), "{second}");
    assert_eq!(second["app_supervised"], true, "{second}");
    assert_ne!(
        second["nonce"], first["nonce"],
        "the service did not restart"
    );
    assert!(
        read_intent(&world.sandbox.data).is_none(),
        "stop intent left over"
    );
    std::thread::sleep(Duration::from_secs(3));
    assert_eq!(ready_record(&world).await["nonce"], second["nonce"]);
    world.sandbox.mark_success();
    Ok(())
}
