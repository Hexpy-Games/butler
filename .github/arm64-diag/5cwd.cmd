@echo off
set PSModuleAnalysisCachePath=%CD%\cache-%DIAG_WHERE%-%RANDOM%.bin
cd /d %SystemRoot%
powershell.exe -NoLogo -NoProfile -NonInteractive -ExecutionPolicy Bypass -Command "1 | Set-Content -Path $env:TEMP\cwd.out"
