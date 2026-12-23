param([ValidateSet('Export','Run')][string]$Mode, [string[]]$Tests, [switch]$WithoutE2eFixtures)
$ErrorActionPreference = 'Stop'
$artifacts = Join-Path $env:PREVIEW_ROOT 'artifacts'
if ($Mode -eq 'Export') {
    New-Item -ItemType Directory -Force $artifacts | Out-Null
    $records = Get-Content "$env:PREVIEW_ROOT/logs/harness-compile.log" |
        Where-Object { $_.StartsWith('{') } | ForEach-Object { $_ | ConvertFrom-Json }
    foreach ($record in $records) {
        if ($record.reason -eq 'compiler-artifact' -and $record.executable -and $record.profile.test) {
            Copy-Item $record.executable "$artifacts/$($record.target.name).exe"
        }
    }
    foreach ($binary in @('butler-agent.exe', 'butler-sandbox.exe', 'e2e-mcp-fixture.exe')) {
        $source = "$env:CARGO_TARGET_DIR/x86_64-pc-windows-msvc/debug/$binary"
        if (!(Test-Path -LiteralPath $source -PathType Leaf)) { throw "Missing Windows E2E binary: $source" }
        Copy-Item -LiteralPath $source -Destination $artifacts
    }
} else {
    if ($env:BUTLER_E2E_TIER -ne 'stub') { throw 'Compiled Windows verification requires BUTLER_E2E_TIER=stub' }
    # Requirement modules describe the target binary, independently of the harness build profile.
    $selection = if ($WithoutE2eFixtures) { @('--skip', '::requires_e2e_fixtures::') } else { @() }
    # Each scenario module lives in exactly one exported e2e_<domain>.exe.
    function Find-Harness([string]$Module) {
        foreach ($exe in Get-ChildItem "$artifacts/e2e_*.exe") {
            $ErrorActionPreference = 'Continue'
            $listed = & $exe.FullName "$Module`::" @selection --list
            $ErrorActionPreference = 'Stop'
            if ($LASTEXITCODE -eq 0 -and @($listed | Where-Object { $_ -match ': test$' -and $_.StartsWith("$Module`::") }).Count) { return $exe.FullName }
        }
        return $null
    }
    if ($WithoutE2eFixtures) { $env:BUTLER_E2E_WITHOUT_FIXTURES = '1' }
    # Hosted %TEMP% is on the C: OS disk, whose sync stalls (20 s seen) exceed hang waits.
    # Keep sandboxes on the RUNNER_TEMP disk with HOME and BUTLER_DATA.
    # BUTLER_E2E_TMP_ROOT selects a shorter root for fixtures that hold repository checkouts,
    # so Windows path limits come from the product, not from the runner layout.
    $env:TMP = if ($env:BUTLER_E2E_TMP_ROOT) { $env:BUTLER_E2E_TMP_ROOT } else { Join-Path $env:PREVIEW_ROOT 'tmp' }
    $env:TEMP = $env:TMP
    New-Item -ItemType Directory -Force $env:TMP | Out-Null
    $fixtures = Join-Path $env:TMP 'butler-e2e'
    $env:BUTLER_E2E_SKIPPED = Join-Path $env:PREVIEW_ROOT 'logs/e2e-skipped.txt'
    Remove-Item -Force -ErrorAction SilentlyContinue $env:BUTLER_E2E_SKIPPED
    $rows = Join-Path $env:PREVIEW_ROOT 'logs/test-results.tsv'
    $failedModules = @()
    foreach ($test in $Tests) {
        $env:HOME = Join-Path $env:PREVIEW_ROOT ([guid]::NewGuid())
        $env:BUTLER_DATA = Join-Path $env:PREVIEW_ROOT ([guid]::NewGuid())
        New-Item -ItemType Directory $env:HOME,$env:BUTLER_DATA | Out-Null
        $harness = Find-Harness $test
        if (!$harness) {
            Write-Host "Empty E2E selection: $test"
            Add-Content -Encoding UTF8 $rows "failed`t${test}::"
            $failedModules += $test
            continue
        }
        $savedPerf = $env:BUTLER_E2E_PERF
        # The hosted run records command timings; the self-hosted matrix (windows-command-matrix.ps1) enforces the budgets.
        $env:BUTLER_E2E_PERF = '0'
        $threads = if ($test -eq 'windows_commands') { 1 } else { 8 }
        $log = "$env:PREVIEW_ROOT/logs/$test.log"
        $ErrorActionPreference = 'Continue'
        cmd /d /c "`"$harness`" `"$test`::`" $selection --test-threads=$threads --nocapture > `"$log`" 2>&1"
        $testCode = $LASTEXITCODE
        $ErrorActionPreference = 'Stop'
        $moduleFailed = $false
        if ($testCode -ne 0 -and (Test-Path $fixtures)) {
            . "$PSScriptRoot/windows-job-tree.ps1"; Copy-JobTree $fixtures "$env:PREVIEW_ROOT/logs/failures"
        }
        if ($testCode -ne 0) {
            & "$PSScriptRoot/windows-test-log.ps1" -Log $log
            $failing = @(Select-String -Path $log -Pattern '^test (\S+) \.\.\. FAILED' | ForEach-Object { $_.Matches[0].Groups[1].Value })
            if ($failing.Count -eq 0) {
                Add-Content -Encoding UTF8 $rows "failed`t${test}::"
                $moduleFailed = $true
            } else {
                $initialFailures = $failing
                for ($attempt = 1; $attempt -le 2 -and $failing.Count -gt 0; $attempt++) {
                    $names = $failing
                    $ErrorActionPreference = 'Continue'
                    cmd /d /c "`"$harness`" $($names -join ' ') --exact $selection --test-threads=$threads --nocapture > `"$log.retry$attempt`" 2>&1"
                    $retryCode = $LASTEXITCODE
                    $ErrorActionPreference = 'Stop'
                    $retryFailures = @(Select-String -Path "$log.retry$attempt" -Pattern '^test (\S+) \.\.\. FAILED' | ForEach-Object { $_.Matches[0].Groups[1].Value })
                    if ($retryCode -eq 0 -or $retryFailures.Count -gt 0) {
                        $failing = $retryFailures
                    }
                }
                foreach ($name in $initialFailures) {
                    $status = if ($name -in $failing) { 'failed' } else { 'flaky' }
                    Add-Content -Encoding UTF8 $rows "$status`t$name"
                }
                $moduleFailed = $failing.Count -gt 0
            }
        }
        if ($null -eq $savedPerf) { Remove-Item Env:BUTLER_E2E_PERF -ErrorAction SilentlyContinue } else { $env:BUTLER_E2E_PERF = $savedPerf }
        if ($moduleFailed) {
            $failedModules += $test
        } else {
            Add-Content "$env:PREVIEW_ROOT/logs/completed-harnesses.txt" $test
        }
    }
    $ErrorActionPreference = 'Continue'
    python "$PSScriptRoot/../.github/scripts/report-e2e-skips.py" $env:BUTLER_E2E_SKIPPED
    $reportCode = $LASTEXITCODE
    $ErrorActionPreference = 'Stop'
    if ($failedModules.Count -gt 0) { throw "E2E failed: $($failedModules -join ', ')" }
    if ($reportCode -ne 0) { throw "E2E skip report failed" }
}
