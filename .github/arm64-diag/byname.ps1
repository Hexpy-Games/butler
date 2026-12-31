$sw=[Diagnostics.Stopwatch]::StartNew()
Import-Module Microsoft.PowerShell.Management
[Console]::WriteLine("byname ms=$($sw.ElapsedMilliseconds) ok=$?")
"x" | Set-Content byname.out
[Console]::WriteLine("use ms=$($sw.ElapsedMilliseconds) ok=$?")
