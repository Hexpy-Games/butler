# Runs under PowerShell 7 so it never warms up Windows PowerShell. Records the
# command processes, and what a PowerShell older than 3 s has loaded and waits for.
param($Out)
$seen = @{}
while ($true) {
  $t = [DateTime]::UtcNow.ToString('HH:mm:ss.fff')
  $rows = Get-CimInstance Win32_Process | Where-Object Name -Match '^(powershell|cmd|conhost|butler|MsMpEng|TiWorker|mscorsvw|ngen|WerFault)'
  $lines = foreach ($p in $rows) {
    "$t pid=$($p.ProcessId) parent=$($p.ParentProcessId) $($p.Name) cpu_ms=$([int](($p.KernelModeTime + $p.UserModeTime) / 10000)) read=$($p.ReadOperationCount) started=$($p.CreationDate.ToUniversalTime().ToString('HH:mm:ss.fff')) :: $($p.CommandLine)"
    $age = ((Get-Date) - $p.CreationDate).TotalSeconds
    if ($p.Name -eq 'powershell.exe' -and $age -gt 3 -and $p.CommandLine -match 'NonInteractive' -and $seen[$p.ProcessId] -lt 4) {
      $seen[$p.ProcessId]++
      $g = Get-Process -Id $p.ProcessId -ErrorAction SilentlyContinue
      if ($g) {
        "  SLOW pid=$($p.ProcessId) age=$([int]$age) threads=" + (($g.Threads | ForEach-Object { "$($_.ThreadState)/$($_.WaitReason)/$([int]$_.TotalProcessorTime.TotalMilliseconds)" }) -join ' ')
        "  MODULES " + (($g.Modules | ForEach-Object ModuleName) -join ' ')
      }
    }
  }
  Add-Content $Out (@("$t sample") + $lines) -Encoding UTF8
  Start-Sleep -Milliseconds 700
}
