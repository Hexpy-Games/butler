@echo off
set PSModuleAnalysisCachePath=%CD%\cache-%DIAG_WHERE%-%RANDOM%.bin
set PSModulePath=%SystemRoot%\System32\WindowsPowerShell\v1.0\Modules
powershell.exe -NoLogo -NoProfile -NonInteractive -ExecutionPolicy Bypass -Command "$PID | Set-Content -Encoding ASCII child.pid"
