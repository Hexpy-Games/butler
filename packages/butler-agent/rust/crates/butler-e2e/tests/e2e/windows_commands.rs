//! Native command-tool regression: sanitized Windows environment, quotes,
//! Unicode output, ordinary Downloads observation and Ledger protection.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test assertions"
)]
#[path = "windows_commands/capabilities.rs"]
mod capabilities;
#[path = "windows_commands/capability_stub.rs"]
mod capability_stub;
#[path = "windows_commands/file_paths.rs"]
mod file_paths;
#[path = "windows_commands/file_replace.rs"]
mod file_replace;
#[path = "windows_commands/file_sharing.rs"]
mod file_sharing;
#[path = "windows_commands/invalid_batch.rs"]
mod invalid_batch;
#[path = "windows_commands/observation.rs"]
mod observation;
#[path = "windows_commands/observation_stub.rs"]
mod observation_stub;
#[path = "windows_commands/path_contract.rs"]
mod path_contract;
#[path = "windows_commands/path_messages.rs"]
mod path_messages;
#[path = "windows_commands/private_metadata.rs"]
mod private_metadata;
#[path = "windows_commands/profile_files.rs"]
mod profile_files;
#[path = "windows_commands/profile_observation.rs"]
mod profile_observation;
#[path = "windows_commands/startup.rs"]
mod startup;
#[path = "windows_commands/stub.rs"]
mod stub;
use butler_e2e::e2e::{
    HarnessError,
    gateway::{tool_rows, turn_state},
    scenario::{Scenario, Setup},
};
use serde_json::Value;

#[test]
fn recovery_errors_preserve_command_outcomes() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    butler_e2e::skip_unless!(
        !butler_platform::command_sandbox::POSIX_SHELL,
        "Windows recovery classifications"
    );
    butler_platform::command_sandbox::windows_recovery_contract();
    Ok(())
}

#[test]
fn contained_shell_file_transport() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    butler_e2e::skip_unless!(
        !butler_platform::command_sandbox::POSIX_SHELL,
        "Windows required"
    );
    butler_platform::command_sandbox::windows_shell_file_contract();
    Ok(())
}

/// The agent's per-phase command timings, kept in the test output because the
/// scenario's logs are removed with its sandbox.
fn print_command_timings(scenario: &Scenario) {
    for line in scenario.agent.logs().lines().filter(|line| {
        line.contains("command_phase_timing") || line.contains("command_process_timing")
    }) {
        eprintln!("{line}");
    }
}

async fn log_approval_timeout_diagnostics(
    scenario: &Scenario,
    chat_id: &str,
    turn_id: &str,
) -> Result<(), HarnessError> {
    let turn = scenario.gw.turn(chat_id, turn_id).await?;
    let approvals = scenario.gw.approval_requests(chat_id).await?;
    let matching_approvals = approvals
        .iter()
        .filter(|approval| approval["source_turn_id"] == turn_id)
        .count();
    eprintln!(
        "Windows command approval timeout: turn={turn_id} state={} pending_approvals={} matching_approvals={matching_approvals}",
        turn.as_ref().map(turn_state).unwrap_or("missing"),
        approvals.len()
    );
    print_command_timings(scenario);
    Ok(())
}

async fn run(case: &str, command: &str) -> Result<Value, HarnessError> {
    let mut setup = Setup::new(case)?
        .stub_cassette(stub::cassette(command)?)
        .env("BUTLER_E2E_CANARY", "must-not-reach-command");
    installed_bundle(&mut setup);
    let downloads = setup.sandbox.home.join("Downloads");
    std::fs::create_dir_all(&downloads)?;
    std::fs::write(downloads.join("보고서.txt"), "document")?;
    std::fs::write(downloads.join("사진.png"), "image")?;
    let spaced = setup.sandbox.home.join("Directory with spaces");
    std::fs::create_dir_all(&spaced)?;
    std::fs::write(spaced.join("한국어 파일.txt"), "한국어 경로 출력")?;
    let home = setup.sandbox.home.display().to_string();
    let local = setup.sandbox.home.join("AppData/Local");
    let roaming = setup.sandbox.home.join("AppData/Roaming");
    std::fs::create_dir_all(&local)?;
    std::fs::create_dir_all(&roaming)?;
    let setup = setup
        .env("USERPROFILE", home)
        .env("LOCALAPPDATA", local.display().to_string())
        .env("APPDATA", roaming.display().to_string());
    let s = setup.start().await?;
    let (id, turn) = s.turn("general", stub::PROMPT).await?;
    assert_eq!(turn_state(&turn), "delivered", "{turn}");
    let messages = s.gw.messages("general").await?;
    let rows = tool_rows(&messages, &id);
    let row = rows
        .iter()
        .find(|r| r["safe_tool_name"] == "run_command")
        .expect("command tool row");
    assert!(
        matches!(row["state"].as_str(), Some("delivered" | "failed")),
        "{row}"
    );
    let requests = s.provider()?.requests();
    let definition = requests
        .iter()
        .flat_map(butler_e2e::e2e::chatgpt_wire::functions)
        .find(|tool| tool["name"] == "run_command")
        .expect("model receives the command schema");
    assert!(
        definition["description"]
            .as_str()
            .unwrap()
            .contains("Windows PowerShell 5.1")
    );
    assert!(
        definition["parameters"]["properties"]["command"]["description"]
            .as_str()
            .unwrap()
            .contains("cmd /c")
    );
    let text = requests
        .iter()
        .filter_map(|request| request["input"].as_array())
        .flatten()
        .find(|item| item["type"] == "function_call_output")
        .expect("model receives command result")["output"]
        .as_str()
        .expect("command result JSON");
    let result: Value = serde_json::from_str(text)?;
    let output = result
        .get("output")
        .filter(|v| v.is_object())
        .cloned()
        .unwrap_or(result);
    eprintln!("{case}: {output}");
    if output["timed_out"] == true {
        print_command_timings(&s);
    }
    assert_eq!(
        std::fs::read_to_string(downloads.join("보고서.txt"))?,
        "document"
    );
    assert_eq!(
        std::fs::read_to_string(downloads.join("사진.png"))?,
        "image"
    );
    assert!(
        messages
            .iter()
            .any(|m| m["role"] == "assistant" && m["text"] == stub::ANSWER)
    );
    assert_eq!(std::fs::read_dir(&downloads)?.count(), 2);
    if case == "WIN-DOWNLOADS" && output["exit_code"] == 0 {
        let stdout = output["stdout"].as_str().unwrap_or_default();
        assert_eq!(
            stdout.lines().map(str::trim).collect::<Vec<_>>(),
            vec!["보고서.txt", "사진.png"]
        );
        let requests = s.provider()?.requests();
        assert!(requests.last().unwrap().to_string().contains("보고서.txt"));
        assert!(requests.last().unwrap().to_string().contains("사진.png"));
    }
    let provider = s.provider()?;
    // Name each counted request, so an unexpected model round is diagnosable.
    let served = provider
        .requests()
        .iter()
        .map(|request| {
            let last = request["input"].as_array().and_then(|items| items.last());
            format!(
                "{:.60} | {}",
                request["instructions"].as_str().unwrap_or_default(),
                last.map_or(&Value::Null, |item| &item["type"])
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(
        provider.served(),
        2,
        "requests={served:#?} misses={:?}",
        provider.misses()
    );
    s.finish().await?;
    Ok(output)
}

fn installed_bundle(setup: &mut Setup) {
    if let Some(root) = std::env::var_os("BUTLER_E2E_APP_PAYLOAD") {
        let root = std::path::PathBuf::from(root);
        setup.sandbox.binary = root.join("bin/butler-agent.exe");
        setup.sandbox.resources = root.join("resources");
        setup.sandbox.install = root;
    } else if let Some(root) = std::env::var_os("BUTLER_E2E_INSTALLED_ROOT") {
        let root = std::path::PathBuf::from(root);
        setup.sandbox.binary = root.join("butler-agent.exe");
        setup.sandbox.resources = root.join("resources");
        setup.sandbox.install = root;
    }
}

fn successful(output: &Value, expected: &str) {
    assert_eq!(output["exit_code"], 0, "{output}");
    let text = output["stdout"].as_str().unwrap_or_default();
    assert!(text.contains(expected), "{output}");
    assert!(
        !text.contains('\u{fffd}') && !text.contains('\0'),
        "{output}"
    );
}

#[tokio::test]
async fn windows_command_tool_native_matrix() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    butler_e2e::skip_unless!(
        !butler_platform::command_sandbox::POSIX_SHELL,
        "Windows native commands"
    );
    let system_root = std::env::var("SystemRoot").unwrap_or_default();
    // On a fresh machine the first start of node.exe waits for the disk to read
    // an 80 MB file. Do that outside the timed commands: the matrix checks what
    // Butler passes to a command, not the machine's disk.
    let started = std::time::Instant::now();
    let node = std::process::Command::new("node")
        .args(["-e", "0"])
        .status()?;
    eprintln!("first node start: {:?}", started.elapsed());
    assert!(node.success(), "node must start outside Butler: {node}");
    let mut outputs = Vec::new();
    for (case, command, expected) in [
        (
            "WIN-POWERSHELL",
            r#"powershell.exe -NoProfile -Command "Write-Output '안녕하세요'""#,
            "안녕하세요",
        ),
        (
            "WIN-PS-VARS",
            r#"powershell.exe -NoProfile -Command "$key=Get-Item -LiteralPath 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\User Shell Folders'; $key.Name""#,
            "HKEY_CURRENT_USER",
        ),
        (
            "WIN-REG",
            r#"reg.exe query "HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\User Shell Folders""#,
            "HKEY_CURRENT_USER",
        ),
        (
            "WIN-CMD",
            r#"cmd /c dir "%USERPROFILE%\Downloads""#,
            "보고서.txt",
        ),
        (
            "WIN-CMD-OUTER",
            r#"cmd /c "echo 한국어 출력& type "%USERPROFILE%\Directory with spaces\한국어 파일.txt"""#,
            "한국어 출력\r\n한국어 경로 출력",
        ),
        (
            "WIN-CMD-D",
            r#"cmd.exe /d /c type "%USERPROFILE%\Directory with spaces\한국어 파일.txt""#,
            "한국어 경로 출력",
        ),
        (
            "WIN-CMD-D-OUTER",
            r#"cmd.exe /d /c "echo 한국어 출력& type "%USERPROFILE%\Directory with spaces\한국어 파일.txt"""#,
            "한국어 출력\r\n한국어 경로 출력",
        ),
        (
            "WIN-CMD-S",
            r#"cmd /s /c type "%USERPROFILE%\Directory with spaces\한국어 파일.txt""#,
            "한국어 경로 출력",
        ),
        (
            "WIN-CMD-S-OUTER",
            r#"cmd /s /c "echo 한국어 출력& type "%USERPROFILE%\Directory with spaces\한국어 파일.txt"""#,
            "한국어 출력\r\n한국어 경로 출력",
        ),
        (
            "WIN-NODE",
            r#"node -e "console.log('안녕하세요'); console.log(require('fs').readdirSync(process.env.USERPROFILE+'/Downloads'))""#,
            "안녕하세요",
        ),
        (
            "WIN-PYTHON",
            r#"python -B -c "import os; print('안녕하세요'); print(hex(0 & 0xffffffff)); print(os.listdir(os.path.join(os.environ['USERPROFILE'],'Downloads')))""#,
            "보고서.txt",
        ),
        (
            "WIN-DIR",
            r#"dir "$env:USERPROFILE\Downloads" -Name | Sort-Object"#,
            "보고서.txt",
        ),
        (
            "WIN-DOWNLOADS",
            r#"Get-ChildItem -LiteralPath "$env:USERPROFILE\Downloads" | Sort-Object Name | Select-Object -ExpandProperty Name"#,
            "사진.png",
        ),
        (
            "WIN-UTF16",
            r"$b=[Text.Encoding]::Unicode.GetBytes('Windows PowerShell 안녕하세요 😀'); [Console]::OpenStandardOutput().Write($b,0,$b.Length)",
            "안녕하세요 😀",
        ),
        (
            "WIN-UTF16-BE-SPLIT",
            r"$b=[Text.Encoding]::BigEndianUnicode.GetPreamble()+[Text.Encoding]::BigEndianUnicode.GetBytes('Windows PowerShell 안녕하세요 😀'); $s=[Console]::OpenStandardOutput(); foreach ($byte in $b) { $s.WriteByte($byte); $s.Flush(); Start-Sleep -Milliseconds 1 }",
            "안녕하세요 😀",
        ),
        (
            "WIN-ENV",
            r"if (Test-Path Env:BUTLER_E2E_CANARY) { throw 'Host variable leaked' }; $env:SystemRoot",
            system_root.as_str(),
        ),
    ] {
        outputs.push((run(case, command).await?, expected));
    }
    for (output, expected) in outputs {
        successful(&output, expected);
    }
    Ok(())
}

#[tokio::test]
async fn quoted_bitwise_and_is_not_a_background_ledger_write() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let command = if butler_platform::command_sandbox::POSIX_SHELL {
        r#"python3 -B -c "print(hex(0 & 0xffffffff))""#
    } else {
        r#"python -B -c "print(hex(0 & 0xffffffff))""#
    };
    successful(&run("QUOTED-AND", command).await?, "0x0");
    Ok(())
}

#[tokio::test]
async fn command_tool_still_refuses_ledger_writes() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let output = run(
        "LEDGER-GUARD",
        "echo changed > .project-ledger/records.json",
    )
    .await?;
    assert_eq!(output["error"]["code"], "protected_path", "{output}");
    assert!(output.get("exit_code").is_none(), "{output}");
    Ok(())
}

#[tokio::test]
async fn windows_ledger_case_alias_is_still_protected() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    butler_e2e::skip_unless!(
        !butler_platform::command_sandbox::POSIX_SHELL,
        "Windows case aliases"
    );
    let output = run(
        "LEDGER-CASE",
        r"echo changed > .PROJECT-LEDGER\records.json",
    )
    .await?;
    assert_eq!(output["error"]["code"], "protected_path", "{output}");
    Ok(())
}

#[tokio::test]
async fn powershell_ledger_cmdlets_and_aliases_stay_protected() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    butler_e2e::skip_unless!(
        !butler_platform::command_sandbox::POSIX_SHELL,
        "Windows native shell"
    );
    for command in [
        "Set-Content -LiteralPath '.PROJECT-LEDGER/records.json' -Value changed",
        "sc .PROJECT-LEDGER/records.json changed",
        "copy ordinary.txt .PROJECT-LEDGER/records.json",
        "ren .PROJECT-LEDGER/records.json changed.json",
    ] {
        let output = run("PS-LEDGER-GUARD", command).await?;
        assert_eq!(output["error"]["code"], "protected_path", "{output}");
    }
    Ok(())
}

#[tokio::test]
async fn powershell_file_aliases_preserve_unicode_contents() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    butler_e2e::skip_unless!(
        !butler_platform::command_sandbox::POSIX_SHELL,
        "Windows native shell"
    );
    let command = r"$ErrorActionPreference='Stop'; Set-Content -Encoding UTF8 -NoNewline -LiteralPath '새 파일.txt' -Value '안녕하세요'; copy '새 파일.txt' '복사.txt'; ren '복사.txt' '이름 바꾼 파일.txt'; type '이름 바꾼 파일.txt'; dir -Name '*.txt' | Sort-Object";
    let output = run("PS-FILE-ALIASES", command).await?;
    successful(&output, "안녕하세요");
    assert_eq!(
        output["stdout"]
            .as_str()
            .unwrap()
            .lines()
            .map(str::trim)
            .collect::<Vec<_>>(),
        vec!["안녕하세요", "새 파일.txt", "이름 바꾼 파일.txt"]
    );
    Ok(())
}
