# Certification kit check for verify-msix.ps1; dot-sourced, uses its script variables.
function Test-Certification {
    $ok = $false
    $detail = ''
    try {
        $appcert = "${env:ProgramFiles(x86)}\Windows Kits\10\App Certification Kit\appcert.exe"
        if (-not (Test-Path -LiteralPath $appcert)) {
            if ($arch -eq 'arm64' -and (Get-CimInstance Win32_Processor -Filter 'Architecture = 12' -ErrorAction SilentlyContinue)) {
                Skip 'wack_passes' 'NOT CERTIFIED: this ARM64 computer has no appcert.exe, so the Windows App Certification Kit did not run'
                return
            }
            throw 'appcert.exe not found in the Windows SDK'
        }
        & $appcert reset | Out-Null
        Remove-Item -LiteralPath "$Out\wack-report.xml" -ErrorAction SilentlyContinue
        & $appcert test -appxpackagepath "$Work\Butler.msix" -reportoutputpath "$Out\wack-report.xml" | Out-File -LiteralPath "$Out\wack-stdout.txt"
        [xml]$report = Get-Content -LiteralPath "$Out\wack-report.xml" -Raw
        $failed = @($report.SelectNodes("//TEST[RESULT='FAIL']") | ForEach-Object { $_.NAME })
        $ok = $report.REPORT.OVERALL_RESULT -eq 'PASS'
        $detail = "overall=$($report.REPORT.OVERALL_RESULT); failed: $($failed -join ', ')"
    } catch { $detail = $_.Exception.Message }
    Check 'wack_passes' $ok $detail
}
