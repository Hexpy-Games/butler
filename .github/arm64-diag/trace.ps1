Import-Module "$PSHOME\Modules\Microsoft.PowerShell.Utility\Microsoft.PowerShell.Utility.psd1"
Trace-Command -Name CommandDiscovery,Modules,ModuleAnalysis* -Option All -ListenerOption Timestamp -FilePath "$PWD\trace-$env:DIAG_WHERE.log" -Expression { "x" | Set-Content trace.out }
