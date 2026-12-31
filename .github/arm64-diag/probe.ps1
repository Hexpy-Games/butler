# Core commands and .NET only: nothing here may trigger module discovery early.
$ProgressPreference='SilentlyContinue'
$sw=[Diagnostics.Stopwatch]::StartNew()
function Say($t){[Console]::WriteLine("P $($sw.ElapsedMilliseconds)ms $t")}
$sys="$PSHOME\Modules"
Say "psmodulepath=$env:PSModulePath cwd=$([Environment]::CurrentDirectory) localappdata=$([Environment]::GetFolderPath('LocalApplicationData')) lang=$($ExecutionContext.SessionState.LanguageMode)"
Say "drives=$(($ExecutionContext.SessionState.Drive.GetAll()|ForEach-Object{$_.Name+'='+$_.Root}) -join ',')"
foreach($p in 'C:\','C:\Windows','C:\Windows\System32','C:\Windows\System32\WindowsPowerShell','C:\Windows\System32\WindowsPowerShell\v1.0',$sys,"$sys\Microsoft.PowerShell.Management","$sys\Microsoft.PowerShell.Management\Microsoft.PowerShell.Management.psd1"){
 $a=try{[IO.File]::GetAttributes($p)}catch{$_.Exception.InnerException.GetType().Name}
 $l=try{([IO.Directory]::GetFileSystemEntries($p)).Count}catch{$_.Exception.InnerException.GetType().Name}
 Say "path $p attr=$a entries=$l exists=$([IO.Directory]::Exists($p) -or [IO.File]::Exists($p))"
}
$Error.Clear()
$m=Get-Module -ListAvailable -Name Microsoft.PowerShell.Management
Say "listavailable count=$(@($m).Count) cmdlets=$($m.ExportedCommands.Count) path=$($m.Path) errors=$($Error -join ' | ')"
$Error.Clear()
$c=Get-Command Set-Content -ErrorAction SilentlyContinue
Say "getcommand found=$($null -ne $c) source=$($c.Source) errors=$($Error -join ' | ')"
