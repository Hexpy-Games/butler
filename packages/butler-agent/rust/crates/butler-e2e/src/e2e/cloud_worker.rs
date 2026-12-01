//! A pinned local butler-cloud API Worker with fresh state for each scenario.
pub mod proxy;

use std::fs::{self, File};
use std::net::{Ipv4Addr, TcpListener};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use butler_platform::process_control::{self, GroupSignal, Liveness};
use tokio::process::{Child, Command};
use tokio::time::{self, Instant};

use super::{HarnessError, harness_error};

const PIN: &str = include_str!("../../cloud-commit");
const WRANGLER: &str = "node_modules/wrangler/bin/wrangler.js";

pub struct CloudWorker {
    url: String,
    child: Child,
    pid: u32,
    state: PathBuf,
    record: Option<PathBuf>,
}

impl CloudWorker {
    /// Ok(None) means the optional checkout is unconfigured and the skip has been logged.
    pub async fn start() -> Result<Option<Self>, HarnessError> {
        let Some(dir) = std::env::var_os("BUTLER_E2E_CLOUD_DIR") else {
            if std::env::var("BUTLER_E2E_REQUIRE_CLOUD").as_deref() == Ok("1") {
                return Err(harness_error(
                    "BUTLER_E2E_REQUIRE_CLOUD=1 but BUTLER_E2E_CLOUD_DIR is unset",
                ));
            }
            eprintln!(
                "butler-e2e: SKIPPED (Canon online needs a butler-cloud checkout: set BUTLER_E2E_CLOUD_DIR, see E2E/cloud-commit)"
            );
            return Ok(None);
        };
        let api = checkout(Path::new(&dir)).await?;
        reap_orphans(&api);
        let mut attempt = 0;
        loop {
            attempt += 1;
            let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
            let port = listener.local_addr()?.port();
            drop(listener);
            let state = std::env::temp_dir()
                .join(format!("butler-cloud-e2e-{}-{port}", std::process::id()));
            fs::create_dir_all(state.join("home"))?;
            let mut worker = match Self::spawn(&api, port, &state).await {
                Ok(worker) => worker,
                Err(error) => {
                    let _ = fs::remove_dir_all(&state);
                    return Err(error);
                }
            };
            let Some((reason, exited)) = worker.ready().await? else {
                return Ok(Some(worker));
            };
            let log = fs::read_to_string(state.join("wrangler.log"))?;
            if exited
                && attempt < 3
                && (log.contains("EADDRINUSE") || log.contains("Address already in use"))
            {
                continue;
            }
            let lines: Vec<_> = log.lines().collect();
            let tail = lines[lines.len().saturating_sub(40)..].join("\n");
            return Err(harness_error(format!("{reason}\n{tail}")));
        }
    }

    /// The Worker URL on the loopback interface.
    pub fn url(&self) -> &str {
        &self.url
    }

    async fn spawn(api: &Path, port: u16, state: &Path) -> Result<Self, HarnessError> {
        let data = state.join("data");
        let migrations = wrangler(api, state)
            .args(["d1", "migrations", "apply", "DB", "--local", "--persist-to"])
            .arg(&data)
            .output()
            .await?;
        if !migrations.status.success() {
            return Err(harness_error(format!(
                "wrangler migrations failed: {}\n{}",
                String::from_utf8_lossy(&migrations.stdout),
                String::from_utf8_lossy(&migrations.stderr),
            )));
        }

        let log = File::create(state.join("wrangler.log"))?;
        let mut command = wrangler(api, state);
        command
            .args(["dev", "--local", "--ip", "127.0.0.1", "--port"])
            .arg(port.to_string())
            .arg("--persist-to")
            .arg(data)
            .args([
                "--var",
                "ENVIRONMENT:dev",
                "--var",
                "DEV_CODE_EMAIL_DOMAINS:example.com",
                "--var",
                "CODE_PEPPER:e2e-pepper",
                "--var",
                "BILLING_MANUAL_SECRET:e2e-billing",
                "--var",
                "ADMIN_SECRET:e2e-admin",
                "--var",
                "EXPO_ACCESS_TOKEN:e2e-expo",
            ])
            .stdin(Stdio::null())
            .stdout(log.try_clone()?)
            .stderr(log)
            .kill_on_drop(true);
        process_control::isolate_group(command.as_std_mut());
        let child = command.spawn()?;
        let pid = child
            .id()
            .ok_or_else(|| harness_error("wrangler has no process id"))?;
        let mut worker = Self {
            url: format!("http://127.0.0.1:{port}"),
            child,
            pid,
            state: state.to_owned(),
            record: None,
        };
        process_control::contain(&worker.child)?;
        let started = butler_platform::instance::process_started_at_ms(pid);
        if let Some(started) = started {
            let directory = api.join(".wrangler/butler-e2e");
            fs::create_dir_all(&directory)?;
            let record = directory.join(format!("{}-{port}", std::process::id()));
            let state = std::path::absolute(state)?;
            fs::write(&record, format!("{pid} {started} {}\n", state.display()))?;
            worker.record = Some(record);
        }
        Ok(worker)
    }

    async fn ready(&mut self) -> Result<Option<(String, bool)>, HarnessError> {
        let client = reqwest::Client::new();
        let url = format!("{}/v1/me", self.url);
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            if let Some(status) = self.child.try_wait()? {
                return Ok(Some((
                    format!("wrangler exited before ready: {status}"),
                    true,
                )));
            }
            if matches!(
                time::timeout_at(deadline, client.get(&url).send()).await,
                Ok(Ok(_))
            ) {
                return Ok(None);
            }
            if Instant::now() >= deadline {
                return Ok(Some((
                    "wrangler was not ready within 30 s".to_owned(),
                    false,
                )));
            }
            time::sleep_until((Instant::now() + Duration::from_millis(100)).min(deadline)).await;
        }
    }
}

impl Drop for CloudWorker {
    fn drop(&mut self) {
        let _ = process_control::signal_group(self.pid, GroupSignal::Kill);
        let _ = fs::remove_dir_all(&self.state);
        if let Some(record) = &self.record {
            let _ = fs::remove_file(record);
        }
    }
}

fn reap_orphans(api: &Path) {
    let Ok(entries) = fs::read_dir(api.join(".wrangler/butler-e2e")) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some((owner, port)) = name.to_str().and_then(|name| name.split_once('-')) else {
            continue;
        };
        let (Ok(owner), Ok(_)) = (owner.parse::<u32>(), port.parse::<u16>()) else {
            continue;
        };
        if process_control::liveness(owner) != Liveness::Gone {
            continue;
        }
        let record = entry.path();
        if let Ok(contents) = fs::read_to_string(&record)
            && let Some((pid, rest)) = contents.trim_end().split_once(' ')
            && let Some((started, state)) = rest.split_once(' ')
            && let (Ok(pid), Ok(started)) = (pid.parse::<u32>(), started.parse::<i64>())
        {
            match butler_platform::instance::process_started_at_ms(pid) {
                Some(now) if now == started => {
                    let _ = process_control::signal_group(pid, GroupSignal::Kill);
                }
                None if process_control::liveness(pid) != Liveness::Gone => continue,
                _ => {}
            }
            let state = Path::new(state);
            if state
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("butler-cloud-e2e-"))
            {
                let _ = fs::remove_dir_all(state);
            }
        }
        let _ = fs::remove_file(record);
    }
}

async fn checkout(dir: &Path) -> Result<PathBuf, HarnessError> {
    let output = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["rev-parse", "HEAD"])
        .output()
        .await?;
    let pin = PIN.trim();
    let actual = String::from_utf8_lossy(&output.stdout);
    let actual = actual.trim();
    if !output.status.success() || actual != pin {
        return Err(harness_error(format!(
            "butler-cloud checkout is at {actual}; the E2E pin is {pin} (E2E/cloud-commit): git -C {} checkout {pin}",
            dir.display()
        )));
    }
    let api = std::path::absolute(dir.join("apps/api"))?;
    if !api.join(WRANGLER).is_file() {
        return Err(harness_error(format!("run `npm ci` in {}", api.display())));
    }
    Ok(api)
}

fn wrangler(api: &Path, state: &Path) -> Command {
    let mut command = Command::new("node");
    command
        .arg(api.join(WRANGLER))
        .current_dir(api)
        .env("HOME", state.join("home"))
        .env("CI", "1")
        .env("WRANGLER_SEND_METRICS", "false")
        .env("NO_UPDATE_NOTIFIER", "1");
    command
}
