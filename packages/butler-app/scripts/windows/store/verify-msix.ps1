# Signs a copy of the supplied MSIX with a certificate created in the job,
# installs it and checks Store-build behaviour against the unpacked App.
# Trusts a certificate and installs a package: disposable GitHub-hosted runners only.
param([Parameter(Mandatory)][string]$AppDir, [Parameter(Mandatory)][string]$Msix, [Parameter(Mandatory)][string]$Out, [Parameter(Mandatory)][string]$Setup)
if ($env:RUNNER_ENVIRONMENT -ne 'github-hosted') { throw 'MSIX verification requires a disposable GitHub-hosted runner' }
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$Out = [IO.Path]::GetFullPath($Out)
$Work = Join-Path $env:RUNNER_TEMP ('butler-msix-check-' + [guid]::NewGuid())
New-Item -ItemType Directory -Force $Out, $Work | Out-Null
$script:Failures = 0
$id = Get-Content -Raw "$PSScriptRoot\identity.json" | ConvertFrom-Json
$Identity = $id.name
$Data = "$env:USERPROFILE\.butler"
$run = [guid]::NewGuid().ToString('N')
$previewTitle = "preview-$run"
$storeTitle = "store-$run"
$mxcMarker = "store-check-mxc-$run"
$mxcCommand = "powershell -NoProfile -Command '[Threading.Thread]::Sleep(600000)'"
$sentinel = "$Data\sentinel-$run.txt"

function Check([string]$Name, [bool]$Ok, [string]$Detail) {
    $label = if ($Ok) { 'PASS' } else { $script:Failures++; 'FAIL' }
    $line = "${label} ${Name}: $Detail"
    Add-Content -LiteralPath "$Out\results.txt" -Value $line
    Write-Host $line
}
Add-Type -TypeDefinition @"
using System; using System.Runtime.InteropServices; using System.Text;
public static class PkgId {
    [DllImport("kernel32.dll", SetLastError=true)] static extern IntPtr OpenProcess(uint access, bool inherit, int pid);
    [DllImport("kernel32.dll")] static extern bool CloseHandle(IntPtr h);
    [DllImport("kernel32.dll", CharSet=CharSet.Unicode)] static extern int GetPackageFullName(IntPtr h, ref uint len, StringBuilder name);
    public static string OfPid(int pid) {
        IntPtr h = OpenProcess(0x1000, false, pid);
        if (h == IntPtr.Zero) return "?";
        try {
            uint len = 512;
            var sb = new StringBuilder(512);
            int result = GetPackageFullName(h, ref len, sb);
            if (result == 0) return sb.ToString();
            return result == 15700 ? "" : "?";
        }
        finally { CloseHandle(h); }
    }
}
"@
function Get-Tree([int[]]$Roots) {
    $all = @(Get-CimInstance Win32_Process)
    $ids = New-Object 'System.Collections.Generic.HashSet[int]'
    $born = @{}; foreach ($p in $all) { $born[[int]$p.ProcessId] = $p.CreationDate }
    foreach ($id in $Roots) { [void]$ids.Add($id) }
    do {
        $added = $false
        foreach ($p in $all) {
            if (-not $ids.Contains([int]$p.ParentProcessId)) { continue }
            $parent = $born[[int]$p.ParentProcessId]
            if ($parent -and $p.CreationDate -and $p.CreationDate -lt $parent) { if (-not $ids.Contains([int]$p.ProcessId)) { Write-Host "DIAG reused parent id: $($p.Name) pid=$($p.ProcessId) parent=$($p.ParentProcessId) born=$($p.CreationDate.ToString('o')) parentBorn=$($parent.ToString('o'))" }; continue }
            if ($ids.Add([int]$p.ProcessId)) { $added = $true }
        }
    } while ($added)
    $all | Where-Object { $ids.Contains([int]$_.ProcessId) }
}
function Wait-Until([scriptblock]$Cond, [int]$Seconds) {
    $deadline = (Get-Date).AddSeconds($Seconds)
    do {
        if (& $Cond) { return $true }
        Start-Sleep -Seconds 1
    } while ((Get-Date) -lt $deadline)
    return $false
}
function Invoke-InPackage([string]$Name, [string]$CommandLine) {
    Set-Content -LiteralPath "$Work\$Name.cmd" -Encoding ASCII -Value @"
@echo off
$CommandLine > "$Out\$Name.out" 2>&1
echo %ERRORLEVEL%> "$Out\$Name.exit"
"@
    Invoke-CommandInDesktopPackage -PackageFamilyName $pfn -AppId Butler -Command "$env:SystemRoot\System32\cmd.exe" -Args "/c `"$Work\$Name.cmd`""
    if (-not (Wait-Until { Test-Path "$Out\$Name.exit" } 120)) { return @{ exit = -1; out = '' } }
    return @{ exit = [int](Get-Content "$Out\$Name.exit" -Raw); out = (Get-Content "$Out\$Name.out" -Raw) }
}
function Read-Token { (Get-Content "$Data\app\runtime\auth\local-agent-auth.json" -Raw | ConvertFrom-Json).token }
function Get-Gateway($Tree) {
    $ids = @($Tree | Where-Object { $_.Name -eq 'butler-agent.exe' } | ForEach-Object { [int]$_.ProcessId })
    Get-NetTCPConnection -State Listen -ErrorAction SilentlyContinue |
        Where-Object { $ids -contains [int]$_.OwningProcess } | Select-Object -ExpandProperty LocalPort -Unique
}
function Invoke-Gateway([int]$Port, [string]$Path, [string]$Method = 'Get', [string]$Body, [int]$Timeout = 10) {
    $params = @{
        Uri = "http://127.0.0.1:$Port$Path"
        Method = $Method
        Headers = @{ Authorization = 'Bearer ' + (Read-Token) }
        TimeoutSec = $Timeout
    }
    if ($Body) { $params.ContentType = 'application/json'; $params.Body = $Body }
    Invoke-RestMethod @params
}
. "$PSScriptRoot\verify-msix-sandbox.ps1"
function Wait-Gateway([scriptblock]$Tree) {
    # The Agent listens on more than one port; identify the App gateway by authenticated health.
    $deadline = (Get-Date).AddSeconds(300)
    do {
        foreach ($candidate in @(Get-Gateway @(& $Tree))) {
            try {
                $null = Invoke-Gateway $candidate '/health' -Timeout 5
                return $candidate
            } catch { }
        }
        Start-Sleep -Seconds 1
    } while ((Get-Date) -lt $deadline)
}
function Get-RedirectedData([string]$PackageData) {
    Get-ChildItem -LiteralPath $PackageData -Force -Recurse -Filter '.butler' |
        Select-Object -ExpandProperty FullName
}
function Find-SdkTool([string]$Name) {
    $hit = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\10.*\x64\$Name" -ErrorAction SilentlyContinue |
        Sort-Object { [version]$_.Directory.Parent.Name } -Descending | Select-Object -First 1
    if (-not $hit) { throw "$Name not found in the Windows SDK" }
    $hit.FullName
}

$appExe = "$AppDir\Butler.exe"
$reader = [IO.BinaryReader]::new([IO.File]::OpenRead($appExe))
try {
    $reader.BaseStream.Position = 0x3c
    $reader.BaseStream.Position = $reader.ReadUInt32()
    if ($reader.ReadUInt32() -ne 0x00004550) { throw "Expected a PE header: $appExe" }
    $arch = @{ 0x8664 = 'x64'; 0xAA64 = 'arm64' }[[int]$reader.ReadUInt16()]
    if (-not $arch) { throw "Expected a Windows x64 or ARM64 executable: $appExe" }
} finally { $reader.Dispose() }
Copy-Item -LiteralPath $Msix -Destination "$Work\Butler.msix"
$cert = New-SelfSignedCertificate -Type Custom -Subject $id.publisher -KeyUsage DigitalSignature `
    -FriendlyName 'Butler store check' -CertStoreLocation 'Cert:\CurrentUser\My' `
    -TextExtension @('2.5.29.37={text}1.3.6.1.5.5.7.3.3', '2.5.29.19={text}')
Export-Certificate -Cert $cert -FilePath "$Work\store-check.cer" | Out-Null
Import-Certificate -FilePath "$Work\store-check.cer" -CertStoreLocation 'Cert:\LocalMachine\TrustedPeople' | Out-Null
& (Find-SdkTool 'signtool.exe') sign /fd SHA256 /sha1 $cert.Thumbprint /s My "$Work\Butler.msix"
if ($LASTEXITCODE -ne 0) { throw "MSIX signing exited $LASTEXITCODE" }

$previewInstall = "$env:LOCALAPPDATA\butler-app"
$previewStub = "$previewInstall\Butler.exe"
$updater = "$previewInstall\Update.exe"
$setupProcess = Start-Process -FilePath $Setup -ArgumentList '--silent' -Wait -PassThru
if ($setupProcess.ExitCode -ne 0) { throw "Preview Setup exited $($setupProcess.ExitCode)" }
if (-not (Wait-Until { (Test-Path $updater) -and (Test-Path $previewStub) } 120)) { throw 'Preview App did not install' }
$previewProcesses = {
    Get-CimInstance Win32_Process | Where-Object {
        $_.ExecutablePath -and $_.ExecutablePath.StartsWith("$previewInstall\", [StringComparison]::OrdinalIgnoreCase)
    }
}
Start-Process $previewStub -RedirectStandardOutput "$Out\preview-stdout.txt" -RedirectStandardError "$Out\preview-stderr.txt"
try {
    $port = Wait-Gateway $previewProcesses
    if (-not $port) { throw 'Preview App gateway did not start' }
    $null = Invoke-Gateway $port '/sessions' Post (@{ kind = 'chat'; title = $previewTitle } | ConvertTo-Json -Compress)
    Set-Content -LiteralPath $sentinel -Value $run
} finally {
    $ids = @(& $previewProcesses | ForEach-Object { [int]$_.ProcessId })
    $ids | ForEach-Object { Stop-Process -Id $_ -Force -ErrorAction SilentlyContinue }
    if ($ids.Count -gt 0 -and -not (Wait-Until { @(Get-Process -Id $ids -ErrorAction SilentlyContinue).Count -eq 0 } 30)) { throw 'Preview tree did not stop' }
}
$uninstall = Start-Process $updater -ArgumentList '--uninstall', '--silent' -Wait -PassThru
if ($uninstall.ExitCode -ne 0) { throw "Preview uninstall exited $($uninstall.ExitCode)" }
if (-not (Wait-Until { -not (Test-Path $previewStub) } 120)) { throw 'Preview App did not uninstall' }
Check 'preview_uninstall_keeps_settings_file_and_sentinel' ((Test-Path $sentinel) -and (Test-Path "$Data\butler.config.json")) 'settings file and sentinel exist after preview uninstall'

Add-AppxPackage -Path "$Work\Butler.msix"
$pkg = Get-AppxPackage -Name $Identity
Check 'package_architecture' ("$($pkg.Architecture)" -eq $arch) "installed=$($pkg.Architecture); App=$arch"
$pfn = $pkg.PackageFamilyName
$Install = $pkg.InstallLocation
$Agent = "$Install\resources\bundled-agent\bin\butler-agent.exe"
$guid = [guid]::NewGuid().ToString()
$folder = "$env:APPDATA\ButlerStoreCheck-$guid"
$hooks = @{
    version = 1
    hooks = @(
        @{ id = 'store-check-write'; event = 'SessionStart'; type = 'command'; timeout_ms = 30000
            command = "mkdir `"$folder`" && echo x> `"$folder\x.txt`" && reg add HKCU\Software\ButlerStoreCheck /v probe /t REG_SZ /d $guid /f" },
        @{ id = 'store-check-wait'; event = 'SessionStart'; type = 'command'; async = $true; timeout_ms = 600000
            command = 'ping -n 600 127.0.0.1 >nul' }
    )
}
$unpackagedIds = @()
$stub = $null
try {

try {
    $unpackaged = Start-Process "$AppDir\Butler.exe" -PassThru -RedirectStandardOutput "$Out\unpackaged-stdout.txt" -RedirectStandardError "$Out\unpackaged-stderr.txt"
    $unpackagedIds = @($unpackaged.Id)
    if (-not (Wait-Until { Get-Gateway (Get-Tree @($unpackaged.Id)) } 180)) { throw 'Unpackaged App gateway did not start' }
    Start-Process "shell:AppsFolder\$pfn!Butler"
    Start-Sleep -Seconds 30
    $packaged = @(Get-CimInstance Win32_Process | Where-Object { [PkgId]::OfPid([int]$_.ProcessId) -eq $pkg.PackageFullName })
    Check 'second_instance_refused' ($packaged.Count -eq 0 -and $null -ne (Get-Process -Id $unpackaged.Id -ErrorAction SilentlyContinue)) 'package identity absent; unpackaged App still running'
    $unpackagedIds = @(Get-Tree @($unpackaged.Id) | ForEach-Object { [int]$_.ProcessId })
    $unpackagedIds | ForEach-Object { Stop-Process -Id $_ -Force -ErrorAction SilentlyContinue }
    if (-not (Wait-Until { @(Get-Process -Id $unpackagedIds -ErrorAction SilentlyContinue).Count -eq 0 } 30)) { throw 'Unpackaged tree did not stop' }

    $configPath = "$Data\butler.config.json"
    $config = [IO.File]::ReadAllText($configPath) | ConvertFrom-Json
    if (-not $config.PSObject.Properties['system']) { $config | Add-Member -NotePropertyName system -NotePropertyValue ([pscustomobject]@{}) }
    $config.system | Add-Member -NotePropertyName defaultModel -NotePropertyValue 'openai/gpt-6-sol' -Force
    $config.system | Add-Member -NotePropertyName openaiModel -NotePropertyValue 'gpt-6-sol' -Force
    [IO.File]::WriteAllText($configPath, ($config | ConvertTo-Json -Depth 20))
    $stub = Start-StubProvider
    $stubStartedOrExited = Wait-Until {
        if ($stub.Process.HasExited) { return $true }
        $client = New-Object Net.Sockets.TcpClient
        try {
            $client.Connect('127.0.0.1', $stub.Port)
            return $true
        } catch { return $false }
        finally { $client.Dispose() }
    } 15
    if ($stub.Process.HasExited) { throw "Stub provider exited: $(Get-Content -LiteralPath "$Out\stub-provider.err" -Raw)" }
    if (-not $stubStartedOrExited) { throw 'Stub provider did not listen within 15 seconds' }
    $sandboxExe = (Get-ChildItem -LiteralPath $AppDir -Recurse -Filter 'butler-sandbox.exe' | Select-Object -First 1).FullName
    if (-not $sandboxExe) { throw 'butler-sandbox.exe is missing from the App' }
    $mxcProbe = ((& $sandboxExe --probe) -join ' ').Trim()
    $mxcAvailable = $mxcProbe -eq 'partial'
    Write-AppLaunch
    [IO.File]::WriteAllText("$Data\hooks.json", ($hooks | ConvertTo-Json -Depth 5))
    Invoke-CommandInDesktopPackage -PackageFamilyName $pfn -AppId Butler -Command "$env:SystemRoot\System32\cmd.exe" -Args "/c `"$Work\applaunch.cmd`""
    $port = Wait-Gateway {
        Get-CimInstance Win32_Process | Where-Object { [PkgId]::OfPid([int]$_.ProcessId) -eq $pkg.PackageFullName }
    }
    $healthy = [bool]$port
    Check 'app_agent_gateway_start' $healthy "gateway port=$port; authenticated health=$healthy"
    $ok = $false
    try {
        $status = & butler.exe status --data "$Data" --json | ConvertFrom-Json
        $ok = $LASTEXITCODE -eq 0 -and $status.data.services.items[0].status -eq 'online'
    } catch { Write-Host "check error: $($_.Exception.Message)" }
    Check 'app_execution_alias_status' $ok 'butler status reports the running Store Agent online'
    $ok = $false
    try {
        $sessions = (Invoke-Gateway $port '/sessions').data.sessions
        $ok = $previewTitle -in @($sessions | ForEach-Object { $_.title })
    } catch { Write-Host "check error: $($_.Exception.Message)" }
    Check 'preview_data_opens_in_store_package' $ok 'preview chat listed by the Store gateway'
    try {
        $null = Invoke-Gateway $port '/sessions' Post (@{ kind = 'chat'; title = $storeTitle } | ConvertTo-Json -Compress)
    } catch { Write-Host "check error: $($_.Exception.Message)" }
    $ping = $null
    $pingPackage = ''
    $ok = $false
    try {
        $packaged = @(Get-CimInstance Win32_Process | Where-Object { [PkgId]::OfPid([int]$_.ProcessId) -eq $pkg.PackageFullName })
        $roots = @($packaged | ForEach-Object { [int]$_.ProcessId })
        if (Wait-Until { Get-Tree $roots | Where-Object Name -eq 'PING.EXE' | Select-Object -First 1 } 60) {
            $ping = Get-Tree $roots | Where-Object Name -eq 'PING.EXE' | Select-Object -First 1
            $pingPackage = [PkgId]::OfPid([int]$ping.ProcessId)
            $ok = $pingPackage -eq ''
        }
    } catch { Write-Host "check error: $($_.Exception.Message)" }
    $pingPid = if ($ping) { $ping.ProcessId }
    Check 'agent_children_outside_package' $ok "ping pid=$pingPid; package='$pingPackage'"
    $ok = $false
    try {
        $ok = (Test-Path "$folder\x.txt") -and (Get-ItemPropertyValue 'HKCU:\Software\ButlerStoreCheck' -Name probe) -eq $guid
    } catch { Write-Host "check error: $($_.Exception.Message)" }
    Check 'shell_writes_visible_outside' $ok 'AppData file and HKCU probe visible outside package'

    $ok = $false
    $helperPid = $mxcPingPid = $helperPackage = $mxcPingPackage = $null
    try {
        Start-SandboxedCommand $port $storeTitle
        $null = Wait-Until { Get-CimInstance Win32_Process | Where-Object CommandLine -like '*Sleep(600000)*' } 90
        foreach ($helper in (Get-CimInstance Win32_Process -Filter "Name = 'butler-sandbox.exe'")) {
            foreach ($p in (Get-Tree @($helper.ProcessId))) { Write-Host "DIAG $($p.Name) pid=$($p.ProcessId) parent=$($p.ParentProcessId) package='$([PkgId]::OfPid([int]$p.ProcessId))' line=$("$($p.CommandLine)".Substring(0, [Math]::Min(160, "$($p.CommandLine)".Length)))" }
        }
        if (Wait-Until { Find-SandboxedPing } 120) {
            $sandboxed = Find-SandboxedPing
            if ($sandboxed) {
                $helperPid = [int]$sandboxed.Helper.ProcessId
                $mxcPingPid = [int]$sandboxed.Ping.ProcessId
                $helperPackage = [PkgId]::OfPid($helperPid)
                $mxcPingPackage = [PkgId]::OfPid($mxcPingPid)
                $ok = $mxcPingPackage -eq ''
            }
        }
    } catch { Write-Host "check error: $($_.Exception.Message)" }
    $detail = "helper pid=$helperPid; package='$helperPackage'; ping pid=$mxcPingPid; package='$mxcPingPackage'"
    if (-not $ok) {
        $pending = 'unavailable'
        $outsideHelper = 'unavailable'
        $stubLog = (Get-Content -LiteralPath "$Out\stub-provider.log" -Tail 5 -ErrorAction SilentlyContinue) -join ' | '
        try {
            $chat = (Invoke-Gateway $port '/sessions').data.sessions | Where-Object title -eq $storeTitle | Select-Object -First 1
            if ($chat) { $pending = (Invoke-Gateway $port "/authority-requests?session_id=$($chat.id)").data.requests.Count }
        } catch { Write-Host "check error: $($_.Exception.Message)" }
        try {
            $helperRoots = @(Get-CimInstance Win32_Process -Filter "Name = 'butler-sandbox.exe'" | Select-Object -ExpandProperty ProcessId)
            $helperTree = @(Get-Tree $helperRoots | Select-Object -ExpandProperty ProcessId)
            $outsideHelper = [bool](Get-CimInstance Win32_Process -Filter "Name = 'PING.EXE'" | Where-Object {
                $_.CommandLine -like '*127.0.0.2*' -and $_.ProcessId -notin $helperTree
            })
        } catch { Write-Host "check error: $($_.Exception.Message)" }
        $detail += "; stub log='$stubLog'; pending authority requests=$pending; ping outside helper=$outsideHelper; probe=$mxcProbe"
        $pings = Get-CimInstance Win32_Process -Filter "Name = 'PING.EXE'" | Where-Object CommandLine -like '*127.0.0.2*'
        $pingDetails = foreach ($process in $pings) {
            $parentName = Get-CimInstance Win32_Process -Filter "ProcessId = $($process.ParentProcessId)" | Select-Object -ExpandProperty Name
            "ping $($process.ProcessId) parent=$parentName/$($process.ParentProcessId) package='$([PkgId]::OfPid([int]$process.ProcessId))'"
        }
        if ($pingDetails) { $detail += "; $($pingDetails -join ', ')" }
    }
    if ($mxcAvailable -or $ok) { Check 'sandboxed_command_outside_package' $ok $detail }
    else { Skip 'sandboxed_command_outside_package' "MXC unavailable on this host (probe=$mxcProbe); $detail" }

    $ok = $false
    try {
        $packageData = "$env:LOCALAPPDATA\Packages\$pfn"
        if (Test-Path -LiteralPath $packageData -PathType Container) {
            $probe = "$packageData\LocalCache\.butler"
            New-Item -ItemType Directory -Path $probe | Out-Null
            try {
                $found = $probe -in @(Get-RedirectedData $packageData)
            } finally {
                Remove-Item -LiteralPath $probe
            }
            $remaining = @(Get-RedirectedData $packageData)
            $ok = $healthy -and $found -and $remaining.Count -eq 0
        }
    } catch { Write-Host "check error: $($_.Exception.Message)" }
    Check 'data_not_redirected' $ok 'found the LocalCache probe; no package-local .butler after probe removal'
    $ok = $false
    try {
        $ok = (Test-Path "$Data\app\electron-user-data\store-user-data-migration.json") -and
            -not (Test-Path "$env:LOCALAPPDATA\Packages\$pfn\LocalCache\Roaming\Butler")
    } catch { Write-Host "check error: $($_.Exception.Message)" }
    $profileNames = (Get-ChildItem -LiteralPath "$Data\app\electron-user-data" -Force -ErrorAction SilentlyContinue | Select-Object -ExpandProperty Name) -join ', '
    Check 'app_profile_outside_appdata' $ok "marker=$(Test-Path "$Data\app\electron-user-data\store-user-data-migration.json"); profile: $profileNames; packageProfile: $((@(Get-ChildItem "$env:LOCALAPPDATA\Packages\$pfn\LocalCache\Roaming\Butler" -Recurse -Force -ErrorAction SilentlyContinue | Select-Object -First 40 | ForEach-Object { $_.FullName.Substring("$env:LOCALAPPDATA\Packages\$pfn\LocalCache\Roaming\Butler".Length) })) -join ', ')"
    $updatesOk = $false
    $statesOk = $false
    $refused = $false
    $component = $null
    $applyCode = $null
    $storeCodes = @('update_store_unassociated', 'update_store_unavailable')
    try {
        $base = "http://127.0.0.1:$port"
        $headers = @{ Authorization = 'Bearer ' + (Read-Token) }
        $post = Invoke-RestMethod -TimeoutSec 10 -Uri "$base/updates/check" -Method Post -Headers $headers -ContentType 'application/json' -Body '{"component":"app"}'
        $component = $post.data.components[0]
        # Unsubmitted, the package has no Store product and updates are refused.
        # Once the listing is live the Store finds the product, reports no update, and apply stages nothing.
        $owned = $component.updater_owner -eq 'store' -and $component.update_available -eq $false
        $unassociated = $component.check_state -eq 'unavailable' -and $component.check_error -in $storeCodes
        $associated = $component.check_state -eq 'ok' -and -not $component.check_error
        $statesOk = $owned -and ($unassociated -or $associated)
        $applied = $false
        try { $null = Invoke-WebRequest -UseBasicParsing -TimeoutSec 10 -Uri "$base/updates/apply" -Method Post -Headers $headers -ContentType 'application/json' -Body '{"component":"app"}'; $applied = $true }
        catch {
            # Windows PowerShell keeps the error response body in ErrorDetails.
            $applyCode = ($_.ErrorDetails.Message | ConvertFrom-Json).error.code
            $refused = $applyCode -in $storeCodes
        }
        $updatesOk = $statesOk -and (($unassociated -and $refused) -or ($associated -and $applied))
    } catch { Write-Host "check error: $($_.Exception.Message)" }
    $storeLine = @((Get-Item "$Out\app-stdout.txt" -ErrorAction SilentlyContinue)) + @(Get-ChildItem "$Data\logs" -Recurse -File -ErrorAction SilentlyContinue) | Select-String -SimpleMatch 'Microsoft Store update call failed' | Select-Object -Last 1 -ExpandProperty Line
    Check 'updates_ask_the_store' $updatesOk "owner=$($component.updater_owner); state=$($component.check_state); error=$($component.check_error); available=$($component.update_available); apply=$applyCode; store=$storeLine"
    Start-Sleep -Seconds 20
    # An accepted apply records its up-to-date result in staged\app.json; nothing may be downloaded or activated.
    $stagedFiles = @(Get-ChildItem "$Data\updates\staged" -Recurse -File -ErrorAction SilentlyContinue)
    $stagedRecord = if (Test-Path "$Data\updates\staged\app.json") { Get-Content -Raw "$Data\updates\staged\app.json" | ConvertFrom-Json } else { $null }
    $nothingStaged = $stagedFiles.Count -eq 0 -or ($stagedFiles.Count -eq 1 -and $stagedFiles[0].Name -eq 'app.json' -and $null -eq $stagedRecord.artifact_path -and $stagedRecord.stage_status -eq 'up_to_date')
    $updateFiles = (@(Get-ChildItem "$Data\updates" -Recurse -File -ErrorAction SilentlyContinue | ForEach-Object { $_.FullName.Substring("$Data\updates".Length) })) -join ', '
    Check 'no_update_check_or_stage' ($nothingStaged -and -not (Test-Path "$Data\updates\artifacts") -and -not (Test-Path "$Data\updates\app-install.log")) "updates: $updateFiles; staged: $(if ($stagedRecord) { "stage_status=$($stagedRecord.stage_status) artifact_path=$($stagedRecord.artifact_path)" } else { 'none' })"
    $links = @(Get-ChildItem "$Install\resources\bundled-agent\bin" -File | Where-Object { $_.Name -like 'butler-agent (*).exe' })
    $logs = @((Get-Item "$Out\app-stdout.txt" -ErrorAction SilentlyContinue)) + @(Get-ChildItem "$Data\logs" -Recurse -File -ErrorAction SilentlyContinue)
    $roleLines = @($logs | Select-String -Pattern 'process role link')
    Check 'no_role_links' ($links.Count -eq 0 -and $roleLines.Count -eq 0) 'no role executables or process role link log lines'
    $ok = $false
    try {
        $packaged = @(Get-CimInstance Win32_Process | Where-Object { [PkgId]::OfPid([int]$_.ProcessId) -eq $pkg.PackageFullName })
        $appPids = @($packaged | Where-Object Name -eq 'Butler.exe' | ForEach-Object { $_.ProcessId })
        $agentHost = ($packaged | Where-Object { $_.Name -eq 'butler-agent.exe' -and $_.ParentProcessId -in $appPids } |
            Select-Object -First 1).ProcessId
        $descendants = @(Get-Tree @($agentHost) | Where-Object ProcessId -ne $agentHost | ForEach-Object { [int]$_.ProcessId })
        if ($mxcAvailable -and ($helperPid -notin $descendants -or $mxcPingPid -notin $descendants)) { throw 'Agent host tree does not include the sandboxed command' }
        if ($pingPid -notin $descendants) { throw 'Agent host tree does not include ping' }
        Stop-Process -Id $agentHost -Force
        $ok = Wait-Until { @(Get-Process -Id $descendants -ErrorAction SilentlyContinue).Count -eq 0 } 30
        $survivors = @(Get-Process -Id $descendants -ErrorAction SilentlyContinue | ForEach-Object { "$($_.ProcessName) ($($_.Id))" })
        $detail = "survivors: $($survivors -join ', ')"
    } catch { $detail = $_.Exception.Message }
    Check 'force_kill_leaves_no_descendants' $ok $detail
} finally {
    $ids = @($unpackagedIds) + @(Get-CimInstance Win32_Process | Where-Object { [PkgId]::OfPid([int]$_.ProcessId) -eq $pkg.PackageFullName } | ForEach-Object { [int]$_.ProcessId })
    $ids | ForEach-Object { Stop-Process -Id $_ -Force -ErrorAction SilentlyContinue }
    if ($ids.Count -gt 0 -and -not (Wait-Until { @(Get-Process -Id $ids -ErrorAction SilentlyContinue).Count -eq 0 } 30)) { throw 'App processes did not stop' }
}

$prefix = "`"$Agent`" --installation-root `"$Install`" --resource-root `"$Install\resources\bundled-agent\resources`""
$roleOk = $false
$stopOk = $false
try {
    $start = Invoke-InPackage 'start' "$prefix start --data `"$Work\role-data`" --json"
    $restart = Invoke-InPackage 'restart' "$prefix restart --data `"$Work\role-data`" --json"
    $stop = Invoke-InPackage 'stop' "$prefix stop --data `"$Work\role-data`" --json"
    $stopOk = $stop.exit -eq 0
    $startJson = $start.out | ConvertFrom-Json
    $restartJson = $restart.out | ConvertFrom-Json
    $roleOk = $start.exit -eq 0 -and $restart.exit -eq 0 -and $null -ne $startJson -and $null -ne $restartJson -and (Test-Path "$Work\role-data\logs\butler-agent-service.stdout.log")
} catch { Write-Host "check error: $($_.Exception.Message)" }
Check 'restart_role_runs' $roleOk 'start/restart JSON succeeded and restart handoff log exists'
Check 'stop' $stopOk 'package-context stop exited zero'

$ok = $false
try { $r = Invoke-InPackage 'st-read' "`"$Agent`" --package-startup-task"; $ok = $r.exit -eq 0 -and ($r.out | ConvertFrom-Json).state -eq 'disabled' } catch { Write-Host "check error: $($_.Exception.Message)" }
Check 'startup_task_read' $ok 'initial state disabled'
$ok = $false
try { $r = Invoke-InPackage 'st-enable' "`"$Agent`" --package-startup-task enable"; $ok = $r.exit -eq 0 -and ($r.out | ConvertFrom-Json).state -eq 'enabled' } catch { Write-Host "check error: $($_.Exception.Message)" }
Check 'startup_task_enable' $ok 'state enabled'
$ok = $false
try {
    $key = "HKCU:\Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\SystemAppData\$pfn\ButlerStartup"
    $state = Get-ItemPropertyValue -LiteralPath $key -Name State
    Set-Content -LiteralPath "$Out\startup-task-registry.txt" -Value "State=$state"
    Set-ItemProperty -LiteralPath $key -Name State -Value 1
    $r = Invoke-InPackage 'st-read2' "`"$Agent`" --package-startup-task"
    $ok = $r.exit -eq 0 -and ($r.out | ConvertFrom-Json).state -eq 'disabled_by_user'
} catch { Write-Host "check error: $($_.Exception.Message)" }
Check 'startup_task_user_off_visible' $ok 'outside user-off registry change reads disabled_by_user'
$ok = $false
try { $r = Invoke-InPackage 'st-disable' "`"$Agent`" --package-startup-task disable"; $ok = $r.exit -eq 0 -and ($r.out | ConvertFrom-Json).state.StartsWith('disabled') } catch { Write-Host "check error: $($_.Exception.Message)" }
Check 'startup_task_disable' $ok 'state starts with disabled'

$ok = $false
$survivors = @()
try {
    Write-AppLaunch
    Invoke-CommandInDesktopPackage -PackageFamilyName $pfn -AppId Butler -Command "$env:SystemRoot\System32\cmd.exe" -Args "/c `"$Work\applaunch.cmd`""
    $port = Wait-Gateway {
        Get-CimInstance Win32_Process | Where-Object { [PkgId]::OfPid([int]$_.ProcessId) -eq $pkg.PackageFullName }
    }
    if (-not $port) { throw 'Store App gateway did not restart' }
    $updateTitle = "store-update-$run"
    $null = Invoke-Gateway $port '/sessions' Post (@{ kind = 'chat'; title = $updateTitle } | ConvertTo-Json -Compress)
    $packaged = @(Get-CimInstance Win32_Process | Where-Object { $_.ExecutablePath -and $_.ExecutablePath.StartsWith("$Install\", [StringComparison]::OrdinalIgnoreCase) })
    $roots = @($packaged | ForEach-Object { [int]$_.ProcessId })
    if (-not (Wait-Until { Get-Tree $roots | Where-Object { $_.Name -eq 'PING.EXE' -and $_.CommandLine -like '*127.0.0.1*' } } 120)) { throw 'Ping did not start before package update' }
    $tree = @(Get-Tree $roots)
    if (-not ($tree | Where-Object { $_.Name -eq 'PING.EXE' -and $_.CommandLine -like '*127.0.0.1*' })) { throw 'Ping is missing from the package update tree' }
    $before = @($tree | ForEach-Object { [int]$_.ProcessId })

    $makeappx = Find-SdkTool 'makeappx.exe'
    & $makeappx unpack /p "$Work\Butler.msix" /d "$Work\update"
    if ($LASTEXITCODE -ne 0) { throw "MSIX unpacking exited $LASTEXITCODE" }
    $manifestPath = "$Work\update\AppxManifest.xml"
    Copy-Item -LiteralPath $manifestPath -Destination $Out
    [xml]$manifest = Get-Content -LiteralPath $manifestPath -Raw
    $version = [version]$manifest.Package.Identity.Version
    $manifest.Package.Identity.Version = "$($version.Major).$($version.Minor).$($version.Build + 1).$($version.Revision)"
    $manifest.Save($manifestPath)
    & $makeappx pack /d "$Work\update" /p "$Work\Butler-update.msix"
    if ($LASTEXITCODE -ne 0) { throw "MSIX packing exited $LASTEXITCODE" }
    & (Find-SdkTool 'signtool.exe') sign /fd SHA256 /sha1 $cert.Thumbprint /s My "$Work\Butler-update.msix"
    if ($LASTEXITCODE -ne 0) { throw "MSIX signing exited $LASTEXITCODE" }
    Add-AppxPackage -Path "$Work\Butler-update.msix" -ForceUpdateFromAnyVersion -ForceApplicationShutdown
    $ok = Wait-Until { @(Get-Process -Id $before -ErrorAction SilentlyContinue).Count -eq 0 } 60
    $survivors = @(Get-Process -Id $before -ErrorAction SilentlyContinue | ForEach-Object { "$($_.ProcessName) ($($_.Id))" })
} catch { Write-Host "check error: $($_.Exception.Message)" }
Check 'package_update_leaves_no_descendants' $ok "survivors: $($survivors -join ', ')"
$pkg = Get-AppxPackage -Name $Identity
$ids = @(Get-CimInstance Win32_Process | Where-Object { [PkgId]::OfPid([int]$_.ProcessId) -eq $pkg.PackageFullName } | ForEach-Object { [int]$_.ProcessId })
$ids | ForEach-Object { Stop-Process -Id $_ -Force -ErrorAction SilentlyContinue }
if ($ids.Count -gt 0 -and -not (Wait-Until { @(Get-Process -Id $ids -ErrorAction SilentlyContinue).Count -eq 0 } 30)) { throw 'App processes did not stop' }

Remove-AppxPackage -Package $pkg.PackageFullName
} finally {
    if ($stub -and -not $stub.Process.HasExited) { Stop-Process -Id $stub.Process.Id -Force -ErrorAction SilentlyContinue }
}
$ok = $false
$detail = ''
try {
    $appcert = "${env:ProgramFiles(x86)}\Windows Kits\10\App Certification Kit\appcert.exe"
    if (-not (Test-Path -LiteralPath $appcert)) { throw 'appcert.exe not found in the Windows SDK' }
    & $appcert reset | Out-Null
    Remove-Item -LiteralPath "$Out\wack-report.xml" -ErrorAction SilentlyContinue
    & $appcert test -appxpackagepath "$Work\Butler.msix" -reportoutputpath "$Out\wack-report.xml" | Out-File -LiteralPath "$Out\wack-stdout.txt"
    [xml]$report = Get-Content -LiteralPath "$Out\wack-report.xml" -Raw
    $failed = @($report.SelectNodes("//TEST[RESULT='FAIL']") | ForEach-Object { $_.NAME })
    $ok = $report.REPORT.OVERALL_RESULT -eq 'PASS'
    $detail = "overall=$($report.REPORT.OVERALL_RESULT); failed: $($failed -join ', ')"
} catch { $detail = $_.Exception.Message }
Check 'wack_passes' $ok $detail
$filesKept = (Test-Path $sentinel) -and (Test-Path "$Data\butler.config.json")
$ok = $false
try { $ok = (Test-Path "$folder\x.txt") -and (Get-ItemPropertyValue 'HKCU:\Software\ButlerStoreCheck' -Name probe) -eq $guid } catch { Write-Host "check error: $($_.Exception.Message)" }
Check 'shell_writes_survive_uninstall' $ok 'AppData file and HKCU probe remain after uninstall'
$unpackaged = Start-Process "$AppDir\Butler.exe" -PassThru -RedirectStandardOutput "$Out\after-uninstall-stdout.txt" -RedirectStandardError "$Out\after-uninstall-stderr.txt"
try {
    $port = Wait-Gateway { Get-Tree @($unpackaged.Id) }
    if (-not $port) { throw 'Unpackaged App gateway did not start after Store uninstall' }
    $titles = @((Invoke-Gateway $port '/sessions').data.sessions | ForEach-Object { $_.title })
    Check 'store_uninstall_keeps_listed_chats_settings_file_and_sentinel' ($filesKept -and $previewTitle -in $titles -and $storeTitle -in $titles) 'settings file and sentinel existed after Store uninstall; both chat titles listed'
} finally {
    $ids = @(Get-Tree @($unpackaged.Id) | ForEach-Object { [int]$_.ProcessId })
    $ids | ForEach-Object { Stop-Process -Id $_ -Force -ErrorAction SilentlyContinue }
    if ($ids.Count -gt 0 -and -not (Wait-Until { @(Get-Process -Id $ids -ErrorAction SilentlyContinue).Count -eq 0 } 30)) { throw 'Unpackaged tree did not stop' }
}
if (Test-Path "$Data\logs") { Copy-Item -LiteralPath "$Data\logs" -Destination "$Out\data-logs" -Recurse -Force -ErrorAction SilentlyContinue }
Get-Content -LiteralPath "$Out\results.txt" | Write-Host
if ($script:Failures -gt 0) { exit 1 }
