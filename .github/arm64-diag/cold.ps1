# Runs under PowerShell 7, without Butler: the exact shell line Butler uses,
# with a fresh profile each time, on a machine that has just started.
param($Parallel, $Rounds)
$env:BUTLER_COMMAND_FILE = "$env:RUNNER_TEMP\cmd.txt"
Set-Content $env:BUTLER_COMMAND_FILE "Get-ChildItem -Name C:\ | Out-Null"
$line = '-NoLogo -NoProfile -NonInteractive -OutputFormat Text -ExecutionPolicy Bypass -Command "$ProgressPreference=''SilentlyContinue''; Import-Module -Name ($PSHOME + ''\Modules\Microsoft.PowerShell.Utility\Microsoft.PowerShell.Utility.psd1''); Import-Module -Name ($PSHOME + ''\Modules\Microsoft.PowerShell.Management\Microsoft.PowerShell.Management.psd1''); Invoke-Expression ([IO.File]::ReadAllText($env:BUTLER_COMMAND_FILE))"'
foreach ($round in 1..$Rounds) {
  $set = foreach ($i in 1..$Parallel) {
    $home2 = "$env:RUNNER_TEMP\cold\$round-$i"
    foreach ($d in 'Local', 'Roaming') { New-Item -ItemType Directory "$home2\AppData\$d" -Force | Out-Null }
    $info = [Diagnostics.ProcessStartInfo]::new("$env:SystemRoot\System32\WindowsPowerShell\v1.0\powershell.exe", $line)
    $info.UseShellExecute = $false
    $info.Environment['USERPROFILE'] = $home2
    $info.Environment['LOCALAPPDATA'] = "$home2\AppData\Local"
    $info.Environment['APPDATA'] = "$home2\AppData\Roaming"
    [Diagnostics.Process]::Start($info)
  }
  $set | ForEach-Object WaitForExit
  "COLD parallel=$Parallel round=$round seconds=" + (($set | ForEach-Object { '{0:n1}' -f ($_.ExitTime - $_.StartTime).TotalSeconds }) -join ' ') + " exit=" + (($set | ForEach-Object ExitCode) -join ' ')
}
