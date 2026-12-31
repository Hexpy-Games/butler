use super::*;

#[test]
fn language_policy_probe() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    butler_e2e::skip_unless!(desktop(), "interactive Windows desktop required");
    let f = Fixture::new("WIN-LANGUAGE")?;
    let probe = std::env::var("BUTLER_E2E_WINDOWS_POLICY_PROBE")
        .map_err(|_| HarnessError("policy probe executable required".into()))?;
    std::fs::copy(probe, f.root.join("policy-probe.exe"))?;
    std::fs::write(
        f.root.join("language-mode.ps1"),
        "$ExecutionContext.SessionState.LanguageMode\r\n",
    )?;
    std::fs::write(
        f.root.join("language.ps1"),
        include_str!("../../../../butler-platform/tests/support/windows-language-matrix.ps1"),
    )?;
    let script = "cmd /c powershell.exe -NoLogo -NoProfile -NonInteractive -OutputFormat Text -ExecutionPolicy Bypass -File language.ps1";
    let plain = command_sandbox::login_shell(script, command_sandbox::ShellAccess::Full, &f.env)
        .map_err(|error| HarnessError(error.to_string()))?;
    let baseline = f.launch(&plain);
    if super::setup_only() {
        assert!(baseline.status.success(), "{baseline:?}");
    }
    setup_complete!(f);
    let contained = f.run(script);
    let product = f.run("$ExecutionContext.SessionState.LanguageMode; [System.Text.UTF8Encoding]::new($false).WebName");
    let matrix = serde_json::json!({
        "host": matrix_output(&baseline), "contained": matrix_output(&contained),
        "product": {"exitCode": product.status.code(),
            "stdout": String::from_utf8_lossy(&product.stdout),
            "stderr": String::from_utf8_lossy(&product.stderr)}
    });
    // Emit before assertions: one failed probe must not hide the other modes.
    eprintln!("WINDOWS_LANGUAGE_MATRIX={matrix}");
    assert!(baseline.status.success(), "{matrix}");
    assert!(contained.status.success(), "{matrix}");
    assert_eq!(
        matrix["contained"]["data"]["fileMode"], "FullLanguage",
        "{matrix}"
    );
    assert!(product.status.success(), "{matrix}");
    let text = String::from_utf8_lossy(&product.stdout);
    assert!(text.lines().any(|line| line == "FullLanguage"), "{matrix}");
    assert!(text.lines().any(|line| line == "utf-8"), "{matrix}");
    for extension in ["ps1", "psm1"] {
        assert_eq!(
            matrix["contained"]["data"]["policy"][format!("policy_file_{extension}_roundtrip")],
            "True",
            "{matrix}"
        );
    }
    assert_eq!(std::fs::read_dir(&f.scratch[0])?.count(), 0);
    assert_eq!(
        std::fs::read_dir(f.setup.sandbox.data.join("sandbox/drives"))?.count(),
        0
    );
    f.finish();
    Ok(())
}
fn matrix_output(output: &Output) -> serde_json::Value {
    serde_json::json!({"exitCode": output.status.code(),
        "data": serde_json::from_slice::<serde_json::Value>(&output.stdout).ok(),
        "stdout": String::from_utf8_lossy(&output.stdout),
        "stderr": String::from_utf8_lossy(&output.stderr)})
}

#[test]
fn host_state_attribution() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    butler_e2e::skip_unless!(!command_sandbox::POSIX_SHELL, "Windows required");
    let f = Fixture::new("WIN-HOST-ATTRIBUTION")?;
    for (name, source) in [
        (
            "windows-host-snapshot.ps1",
            include_str!("../../../../butler-platform/tests/support/windows-host-snapshot.ps1"),
        ),
        (
            "windows-host-snapshot-test.ps1",
            include_str!(
                "../../../../butler-platform/tests/support/windows-host-snapshot-test.ps1"
            ),
        ),
    ] {
        std::fs::write(f.root.join(name), source)?;
    }
    let output = Command::new("powershell.exe")
        .args(["-NoLogo", "-NoProfile", "-NonInteractive", "-File"])
        .arg(f.root.join("windows-host-snapshot-test.ps1"))
        .envs(&f.env)
        .output()?;
    assert!(output.status.success(), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stdout).contains("host_attribution_complete"));
    f.finish();
    Ok(())
}

// Throwaway diagnosis on a research branch; never merged.
#[test]
fn nested_shell_diagnosis() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    butler_e2e::skip_unless!(desktop(), "interactive Windows desktop required");
    let mut f = Fixture::new("WIN-NESTED")?;
    f.env
        .insert("BUTLER_COMMAND_TIMEOUT_MS".into(), "14000".into());
    let ps = "powershell.exe -NoLogo -NoProfile -NonInteractive -Command \"'ok'\"";
    for (name, body) in [
        ("plain", format!("@echo off\r\n{ps}\r\n")),
        ("nul", format!("@echo off\r\n{ps} <nul\r\n")),
        ("cp437", format!("@echo off\r\nchcp 437>nul\r\n{ps}\r\n")),
        (
            "sysdir",
            format!("@echo off\r\ncd /d %SystemRoot%\r\n{ps}\r\n"),
        ),
        (
            "nomodules",
            format!("@echo off\r\nset PSModulePath=\r\n{ps}\r\n"),
        ),
        (
            "stock",
            format!(
                "@echo off\r\nset PSModulePath=%SystemRoot%\\System32\\WindowsPowerShell\\v1.0\\Modules\r\nset TEMP=%SystemRoot%\\Temp\r\nset TMP=%SystemRoot%\\Temp\r\ncd /d %SystemRoot%\r\n{ps}\r\n"
            ),
        ),
    ] {
        std::fs::write(f.root.join(format!("{name}.cmd")), body)?;
    }
    for script in [
        "cmd /c echo ok",
        "cmd /c where powershell.exe",
        "cmd /c set",
        "powershell.exe -NoLogo -NoProfile -NonInteractive -Command \"'ok'\"",
        "cmd /c plain.cmd",
        "cmd /c nul.cmd",
        "cmd /c cp437.cmd",
        "cmd /c sysdir.cmd",
        "cmd /c nomodules.cmd",
        "cmd /c stock.cmd",
        "cmd /c %SystemRoot%\\SysWOW64\\WindowsPowerShell\\v1.0\\powershell.exe -NoProfile -NonInteractive -Command 1",
        "cmd /c pwsh.exe -NoLogo -NoProfile -NonInteractive -Command 1",
        "cmd /c powershell.exe -NoProfile -NonInteractive -Version 5.1 -Command 1",
    ] {
        let snapshot = std::thread::spawn(|| {
            std::thread::sleep(std::time::Duration::from_secs(9));
            Command::new("powershell.exe")
                .args(["-NoProfile", "-NonInteractive", "-Command",
                    "Get-CimInstance Win32_Process | Where-Object { $_.Name -match '^(powershell|pwsh|cmd|conhost|openconsole|butler-sandbox|werfault)' -and $_.CommandLine -notmatch 'Get-CimInstance|cargo|nextest' } | ForEach-Object { $t = (Get-Process -Id $_.ProcessId -ErrorAction SilentlyContinue).Threads | ForEach-Object { \"$($_.ThreadState)/$($_.WaitReason)\" } | Group-Object | ForEach-Object { \"$($_.Name)x$($_.Count)\" }; $m = (Get-Process -Id $_.ProcessId -ErrorAction SilentlyContinue).Modules.Count; \"SNAP pid=$($_.ProcessId) parent=$($_.ParentProcessId) $($_.Name) cpu_ms=$([int](($_.KernelModeTime + $_.UserModeTime) / 10000)) modules=$m threads=[$($t -join ',')] :: $($_.CommandLine)\" }"])
                .output()
        });
        let start = std::time::Instant::now();
        let output = f.run(script);
        let elapsed = start.elapsed();
        eprintln!(
            "NESTED exit={:?} ms={} script={script}\n  out={:?}\n  err={:?}",
            output.status.code(),
            elapsed.as_millis(),
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        if elapsed.as_secs() >= 12
            && let Ok(Ok(snap)) = snapshot.join()
        {
            eprintln!(
                "{}{}",
                String::from_utf8_lossy(&snap.stdout),
                String::from_utf8_lossy(&snap.stderr)
            );
        }
    }
    f.finish();
    Ok(())
}
