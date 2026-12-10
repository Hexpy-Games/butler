param([Parameter(Mandatory=$true)][string]$Agent, [switch]$WithoutE2eFixtures)
$ErrorActionPreference = 'Stop'
$root = Join-Path $env:TEMP ('butler-basic-' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Force $root | Out-Null
& "$PSScriptRoot/windows-protocol-snapshot.ps1" -Output "$root/before.json"
$before = Get-Content "$root/before.json" -Raw
$saved = @{}
$keys = @('HOME','BUTLER_DATA','LOCALAPPDATA','APPDATA','TEMP','TMP',
    'BUTLER_E2E_TIER','BUTLER_E2E_PERF','BUTLER_E2E_BIN','BUTLER_E2E_WITHOUT_FIXTURES','BUTLER_SECRET_STORE',
    'BUTLER_PLATFORM_SYSTEM_SECRETS','BUTLER_APP_DISABLE_SHELL_REGISTRATION','NEXTEST_BIN_EXE_butler-sandbox')
foreach ($key in $keys) { $saved[$key] = [Environment]::GetEnvironmentVariable($key) }
try {
    foreach ($name in @('home','data','local','roaming','tmp')) {
        New-Item -ItemType Directory -Force "$root/$name" | Out-Null
    }
    $env:HOME = "$root/home"
    $env:BUTLER_DATA = "$root/data"
    $env:LOCALAPPDATA = "$root/local"
    $env:APPDATA = "$root/roaming"
    $env:TEMP = "$root/tmp"
    $env:TMP = $env:TEMP
    $env:BUTLER_E2E_TIER = 'stub'
    $env:BUTLER_E2E_PERF = '1'
    $env:BUTLER_E2E_BIN = (Resolve-Path $Agent).Path
    # The test process must probe the same sandbox helper the Agent under test uses.
    [Environment]::SetEnvironmentVariable('NEXTEST_BIN_EXE_butler-sandbox', (Join-Path (Split-Path $env:BUTLER_E2E_BIN) 'butler-sandbox.exe'))
    $env:BUTLER_E2E_WITHOUT_FIXTURES = if ($WithoutE2eFixtures) { '1' } else { $null }
    $env:BUTLER_SECRET_STORE = 'file'
    $env:BUTLER_PLATFORM_SYSTEM_SECRETS = '0'
    $env:BUTLER_APP_DISABLE_SHELL_REGISTRATION = '1'
    $log = Join-Path $env:RUNNER_TEMP 'windows-basic-capabilities.log'
    # Release binaries lack e2e-fixtures; skip fixture-only tests by requirement (#1409).
    $selection = if ($WithoutE2eFixtures) { '--skip ::requires_e2e_fixtures::' } else { '' }
    $ErrorActionPreference = 'Continue'
    cmd /d /c "cargo test --locked --target x86_64-pc-windows-msvc -p butler-e2e --test e2e_os windows_commands:: -- $selection --test-threads=1 --nocapture > `"$log`" 2>&1"
    $testCode = $LASTEXITCODE
    $ErrorActionPreference = 'Stop'
    if ($testCode -ne 0) {
        & "$PSScriptRoot/windows-test-log.ps1" -Log $log
        throw "Windows basic capability suite failed ($testCode)"
    }
} finally {
    & "$PSScriptRoot/windows-protocol-snapshot.ps1" -Output "$root/after.json"
    $after = Get-Content "$root/after.json" -Raw
    foreach ($key in $keys) { [Environment]::SetEnvironmentVariable($key, $saved[$key]) }
    $ErrorActionPreference = 'Continue'
    python -c "import shutil,sys,os,stat;shutil.rmtree(chr(92)*2+'?'+chr(92)+sys.argv[1],onexc=lambda f,p,e:(os.chmod(p,stat.S_IWRITE),f(p)))" $root
    $ErrorActionPreference = 'Stop'
    if ($LASTEXITCODE -ne 0) { throw 'Could not remove isolated test profiles' }
    if ($before -cne $after) { throw 'Runner protocol registration changed' }
    Write-Output 'Protocol registration unchanged'
}
