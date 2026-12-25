//! The App's own log writer around a reset, run by Node from the App's real
//! modules: closed before the reset is sent and silent until the Agent settled
//! it, in the same App or a relaunched one. Skipped where Node is not installed.
use super::*;
use std::process::Stdio;
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines},
    process::{Child, ChildStdin, ChildStdout, Command},
};

/// Each stdin line names a step; its result is answered as one JSON line.
const APP: &str = r#"
import { join } from "node:path";
import { createInterface } from "node:readline";
import { pathToFileURL } from "node:url";
const [electron, dataRoot, serverUrl, token, adminCredential] = process.argv.slice(1);
const load = (name) => import(pathToFileURL(join(electron, name)).href);
const { installAppLogging, appLog } = await load("log/runtime.mjs");
const { requestFullReset } = await load("app-full-reset.mjs");
const { fullResetUnsettled } = await load("app-agent-supervisor.mjs");
const logging = installAppLogging({
  app: { on() {} }, ipcMain: { on() {}, handle() {} }, dataRoot,
  getVersion: async () => "1.0.0", readConfig: async () => null, isSender: () => true,
  resetUnsettled: () => fullResetUnsettled({ butlerData: dataRoot }),
});
const reset = (fetch) => requestFullReset({ operationId: "reset.operation-1" }, {
  ensureReady: async () => {}, fetch, serverUrl, adminCredential,
  authHeaders: () => ({ authorization: `Bearer ${token}` }),
  withLogsClosed: (send) => logging.whileClosed(send),
});
const steps = {
  log: async () => {
    appLog("ERROR", "lifecycle", "agent.exit", { code: 1 });
    // Longer than the writer's batch delay, so a row it accepts is on disk.
    await new Promise((done) => setTimeout(done, 500));
  },
  reset: () => reset(fetch),
  unanswered: () => reset(async (url, init) => {
    // Another App request finds the Agent ready while the reset is on its way.
    logging.resume();
    const response = await fetch(url, init);
    if (init.method === "POST") throw new Error("connection lost");
    return response;
  }),
  resume: () => logging.resume(),
};
for await (const step of createInterface({ input: process.stdin })) {
  console.log(JSON.stringify((await steps[step]()) ?? null));
}
"#;

struct App {
    stdin: ChildStdin,
    replies: Lines<BufReader<ChildStdout>>,
    _child: Child,
}
impl App {
    fn open(s: &Scenario) -> Result<Option<Self>, HarnessError> {
        if std::process::Command::new("node")
            .arg("--version")
            .output()
            .is_err()
        {
            eprintln!("SKIPPED (node is not installed)");
            return Ok(None);
        }
        let electron =
            butler_e2e::e2e::binary::workspace_root().join("../../butler-app/client/electron");
        let mut command = Command::from(s.agent.launch.env_command(Path::new("node")));
        let mut child = command
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .args(["--input-type=module", "-e", APP, "--"])
            .arg(electron)
            .arg(&s.sandbox.data)
            .args([&s.gw.base, &s.gw.token])
            .arg(s.agent.launch.admin_credential().expect("admin credential"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .kill_on_drop(true)
            .spawn()?;
        Ok(Some(Self {
            stdin: child.stdin.take().expect("app stdin"),
            replies: BufReader::new(child.stdout.take().expect("app stdout")).lines(),
            _child: child,
        }))
    }
    async fn step(&mut self, name: &str) -> Result<Value, HarnessError> {
        self.stdin.write_all(format!("{name}\n").as_bytes()).await?;
        let reply = self
            .replies
            .next_line()
            .await?
            .expect("the App process ended");
        Ok(serde_json::from_str(&reply)?)
    }
}
/// Name and size of every App log file; empty when the folder is gone.
fn app_logs(root: &Path) -> std::io::Result<Vec<(std::ffi::OsString, u64)>> {
    let entries = match std::fs::read_dir(root.join("logs/app/main")) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        entries => entries?,
    };
    entries
        .map(|entry| {
            let entry = entry?;
            Ok((entry.file_name(), entry.metadata()?.len()))
        })
        .collect()
}

#[tokio::test]
async fn reset_closes_the_app_log_before_the_agent_moves_data() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let mut s = setup("RESET-APP-LOG")?.start().await?;
    let Some(mut app) = App::open(&s)? else {
        return s.finish().await;
    };
    let root = s.sandbox.data.clone();
    let before = generation(&s).await?;
    app.step("log").await?;
    assert_eq!(app_logs(&root)?.len(), 1);
    assert_eq!(app.step("reset").await?, json!({"ok":true}));
    let closed = app_logs(&root)?;
    assert_eq!(closed.len(), 1);
    s.agent.terminate().await?;
    // The App still runs and logs that exit. The Agent moved the folder, or
    // left it to its next start when it reached its stop deadline.
    app.step("log").await?;
    let left = app_logs(&root)?;
    assert!(left.is_empty() || left == closed, "the App wrote {left:?}");
    s.gw = s.agent.start_again().await?;
    assert_ne!(generation(&s).await?, before);
    app.step("resume").await?;
    app.step("log").await?;
    let logs = app_logs(&root)?;
    assert_eq!(logs.len(), 1);
    assert_ne!(logs[0].0, closed[0].0);
    cleaned(&root).await;
    s.finish().await
}

#[tokio::test]
async fn app_log_stays_closed_until_an_unanswered_reset_is_recovered() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let mut s = setup("RESET-APP-LOG-RELAUNCH")?.start().await?;
    let Some(mut app) = App::open(&s)? else {
        return s.finish().await;
    };
    let root = s.sandbox.data.clone();
    let before = generation(&s).await?;
    app.step("log").await?;
    let old = app_logs(&root)?;
    assert_eq!(app.step("unanswered").await?["ok"], false);
    // The Agent that recorded the reset is still ready; the relaunched App
    // finds its journal.
    for relaunch in [false, true] {
        if relaunch {
            s.agent.kill9()?;
            app = App::open(&s)?.expect("node");
        }
        app.step("resume").await?;
        app.step("log").await?;
        assert_eq!(app_logs(&root)?, old);
    }
    s.gw = s.agent.start_again().await?;
    assert_ne!(generation(&s).await?, before);
    app.step("resume").await?;
    app.step("log").await?;
    let logs = app_logs(&root)?;
    assert_eq!(logs.len(), 1);
    assert_ne!(logs[0].0, old[0].0);
    cleaned(&root).await;
    s.finish().await
}
