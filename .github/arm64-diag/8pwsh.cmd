@echo off
set PSModuleAnalysisCachePath=%CD%\cache-%DIAG_WHERE%-%RANDOM%.bin
pwsh.exe -NoLogo -NoProfile -NonInteractive -Command "$PID | Set-Content -Encoding ASCII child.pid"
