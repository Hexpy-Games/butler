# Records what every relevant process does while the tests run.
param($Out)
while ($true) {
  $t = [DateTime]::UtcNow.ToString('HH:mm:ss.fff')
  $cpu = (Get-CimInstance Win32_Processor | Measure-Object LoadPercentage -Average).Average
  $lines = Get-CimInstance Win32_Process | Where-Object { $_.Name -match '^(powershell|pwsh|cmd|conhost|butler|MsMpEng|WerFault|TiWorker|MpDefender)' } | ForEach-Object {
    "$t pid=$($_.ProcessId) parent=$($_.ParentProcessId) $($_.Name) cpu_ms=$([int](($_.KernelModeTime + $_.UserModeTime) / 10000)) started=$($_.CreationDate.ToUniversalTime().ToString('HH:mm:ss.fff')) :: $($_.CommandLine)"
  }
  Add-Content $Out (@("$t load=$cpu") + $lines) -Encoding UTF8
  Start-Sleep -Milliseconds 1000
}
