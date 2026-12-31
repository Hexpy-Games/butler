@echo off
set PSModuleAnalysisCachePath=%CD%\cache-%DIAG_WHERE%-%RANDOM%.bin
powershell.exe -NoLogo -NoProfile -NonInteractive -ExecutionPolicy Bypass -Command "$PID | Set-Content -Encoding ASCII child.pid"
