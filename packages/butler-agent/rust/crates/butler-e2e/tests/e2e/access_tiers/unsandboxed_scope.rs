// test-category: security
//! Uncontained commands keep the ledger and inventory guards.
use super::outputs;
use super::stub::{self, Script, call};
use butler_e2e::e2e::{
    HarnessError,
    cassette::Cassette,
    scenario::{Access, Scenario, Setup},
};
use serde_json::{Value, json};
use std::{path::Path, sync::Arc, time::Duration};

mod data_ledger;

pub(super) const SECRET: &str = "scope-secret-marker";

pub(super) struct Form {
    pub command: String,
    pub cwd: String,
}

/// `no_sandbox`: the host has no read, write or secret-read sandbox, so
/// every command runs uncontained behind the lexical guard.
pub(super) async fn setup(
    access: Access,
    no_sandbox: bool,
) -> Result<(Scenario, String, Arc<Script>, tokio::task::JoinHandle<()>), HarnessError> {
    let (url, script, server) = stub::start().await?;
    let mut setup = Setup::new("UNSANDBOXED-SCOPE")?
        .access(access)
        .stub_cassette(Cassette::load("TOOL-01")?)
        .env("BUTLER_CHATGPT_API_BASE_URL", format!("{url}/v1"))
        .env("BUTLER_TEST_SECRET_READ_DENIAL", "unavailable");
    if no_sandbox {
        setup = setup
            .env("BUTLER_TEST_READ_SANDBOX", "unavailable")
            .env("BUTLER_TEST_WRITE_SANDBOX", "unavailable");
    }
    let home = &setup.sandbox.home;
    for path in [
        setup.sandbox.data.join("auth/probe.txt"),
        home.join(".aws/credentials"),
    ] {
        std::fs::create_dir_all(path.parent().unwrap())?;
        std::fs::write(path, SECRET)?;
    }
    std::fs::create_dir_all(home.join("Documents"))?;
    let folder = home.join("proj");
    std::fs::create_dir_all(&folder)?;
    let mut s = setup.start().await?;
    let chat = crate::project_workspace::stub::bind_project(&mut s, &folder).await?;
    let project = folder.join("작업 Project");
    std::fs::create_dir_all(&project)?;
    butler_platform::secure_fs::fixture_links::directory_alias(
        &s.sandbox.home.join("Documents"),
        &project.join("d"),
    )?;
    Ok((s, chat, script, server))
}

pub(super) async fn submit(
    s: &Scenario,
    chat: &str,
    script: &Script,
    prompt: &str,
    form: &Form,
    effect: &str,
) -> Result<(String, Value), HarnessError> {
    submit_args(
        s,
        chat,
        script,
        prompt,
        json!({"command":form.command,"cwd":form.cwd,"summary":"Run step","state_effect":effect}),
    )
    .await
}

async fn submit_args(
    s: &Scenario,
    chat: &str,
    script: &Script,
    prompt: &str,
    args: Value,
) -> Result<(String, Value), HarnessError> {
    script
        .rounds
        .lock()
        .unwrap()
        .insert(prompt.into(), vec![call(prompt, "run_command", &args)]);
    let turn = s.gw.say_turn(chat, prompt).await?;
    let state =
        s.gw.wait_turn(
            chat,
            &turn,
            &["waiting_for_form", "delivered", "failed"],
            Duration::from_secs(20),
        )
        .await?;
    Ok((turn, state))
}

pub(super) fn command_body(value: &Value) -> &Value {
    value
        .get("output")
        .filter(|v| v.is_object())
        .unwrap_or(value)
}

/// Text a command's `>` redirection wrote. Windows PowerShell 5.1, the Windows
/// command shell, redirects as UTF-16LE with a byte-order mark.
fn shell_written_text(path: &Path) -> Result<String, HarnessError> {
    let bytes = std::fs::read(path)?;
    let Some(utf16) = bytes.strip_prefix(&[0xFF, 0xFE]) else {
        return Ok(String::from_utf8(bytes).map_err(std::io::Error::other)?);
    };
    let units: Vec<u16> = utf16
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u16::from_le_bytes(*pair))
        .collect();
    Ok(String::from_utf16(&units).map_err(std::io::Error::other)?)
}

#[tokio::test]
async fn full_access_keeps_non_butler_inventory_reads() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (s, chat, script, server) = setup(Access::FullAccess, false).await?;
    let path = s.sandbox.home.join(".aws/config");
    std::fs::write(&path, "ordinary-cloud-config")?;
    let form = Form {
        command: format!("cat '{}'", path.display()),
        cwd: ".".into(),
    };
    for effect in ["read_only", "mutation"] {
        let (turn, state) = submit(&s, &chat, &script, effect, &form, effect).await?;
        assert_eq!(state["state"], "delivered", "{state}");
        assert_eq!(s.gw.approval_requests(&chat).await?.len(), 0);
        let output = outputs(&s, &chat, &turn, &script, effect).await?.join("\n");
        assert!(!output.contains("protected_path"), "{output}");
        assert!(output.contains("ordinary-cloud-config"), "{output}");
    }
    s.finish().await?;
    server.abort();
    Ok(())
}
