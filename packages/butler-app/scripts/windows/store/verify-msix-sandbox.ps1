# Sandbox and model-stub helpers for verify-msix.ps1; dot-sourced, uses its script variables.
function Start-StubProvider {
    $listener = [Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback, 0)
    $listener.Start()
    try { $stubPort = $listener.LocalEndpoint.Port } finally { $listener.Stop() }
    $process = Start-Process powershell -PassThru -WindowStyle Hidden -RedirectStandardOutput "$Out\stub-provider.out" -RedirectStandardError "$Out\stub-provider.err" -ArgumentList @(
        '-NoLogo', '-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass',
        '-File', "`"$PSScriptRoot\stub-provider.ps1`"", '-Port', $stubPort,
        '-Marker', $mxcMarker, '-Command', "`"$mxcCommand`"", '-Log', "`"$Out\stub-provider.log`""
    )
    return @{ Port = $stubPort; Process = $process }
}
function Write-AppLaunch {
    Set-Content -LiteralPath "$Work\applaunch.cmd" -Encoding ASCII -Value @"
@echo off
set OPENAI_BASE_URL=http://127.0.0.1:$($stub.Port)/v1
set OPENAI_API_KEY=store-check-key
"$Install\Butler.exe" > "$Out\app-stdout.txt" 2>&1
"@
}
function Start-SandboxedCommand([int]$Port, [string]$Title) {
    $chat = (Invoke-Gateway $Port '/sessions').data.sessions | Where-Object title -eq $Title | Select-Object -First 1
    if (-not $chat) { throw "Chat '$Title' was not listed" }
    $body = @{ chat_id = $chat.id; text = "$mxcMarker run the check command"; client_message_id = [guid]::NewGuid().ToString() } | ConvertTo-Json -Compress
    $headers = @{ Authorization = 'Bearer ' + (Read-Token) }
    $deadline = [DateTime]::UtcNow.AddSeconds(30)
    while ($true) {
        try {
            $reply = Invoke-WebRequest -UseBasicParsing -TimeoutSec 10 -Uri "http://127.0.0.1:$Port/messages" -Method Post `
                -Headers $headers -ContentType 'application/json' -Body $body
            break
        } catch [System.Net.WebException] {
            if ($null -eq $_.Exception.Response -or [int]$_.Exception.Response.StatusCode -ne 503 -or [DateTime]::UtcNow -ge $deadline) { throw }
            Start-Sleep -Seconds 1
            if ([DateTime]::UtcNow -ge $deadline) { throw }
        }
    }
    if ($reply.StatusCode -ne 202) { throw "POST /messages returned $($reply.StatusCode), expected 202" }
}
function Find-SandboxedPing {
    foreach ($helper in (Get-CimInstance Win32_Process -Filter "Name = 'butler-sandbox.exe'")) {
        $ping = Get-Tree @($helper.ProcessId) | Where-Object { $_.Name -eq 'PING.EXE' -and $_.CommandLine -like '*127.0.0.2*' } | Select-Object -First 1
        if ($ping) { return @{ Helper = $helper; Ping = $ping } }
    }
}
function Skip([string]$Name, [string]$Detail) {
    $line = "SKIP ${Name}: $Detail"
    Add-Content -LiteralPath "$Out\results.txt" -Value $line
    Write-Host $line
}
