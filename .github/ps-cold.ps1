"parent=$($PSVersionTable.PSVersion) PSModulePath=$env:PSModulePath"
foreach ($n in 1..3) {
  $h = Join-Path $env:RUNNER_TEMP "home$n"; New-Item -ItemType Directory "$h/AppData/Local","$h/AppData/Roaming" | Out-Null
  $env:USERPROFILE = $h; $env:LOCALAPPDATA = "$h\AppData\Local"; $env:APPDATA = "$h\AppData\Roaming"
  foreach ($c in "'x'", "Set-Content -LiteralPath '$h\a.txt' -Value b", "Rename-Item -LiteralPath '$h\a.txt' -NewName c.txt", "(Get-FileHash '$h\c.txt').Hash") {
    $w = [Diagnostics.Stopwatch]::StartNew()
    $o = & powershell.exe -NoProfile -NonInteractive -Command $c 2>&1 | Out-String
    "round=$n ms=$($w.ElapsedMilliseconds) exit=$LASTEXITCODE cmd=$($c.Split(' ')[0]) out=$($o.Trim().Split("`n")[0])"
  }
}
exit 0
