@echo off
set PSModuleAnalysisCachePath=%CD%\cache-%DIAG_WHERE%-%RANDOM%.bin
powershell.exe -NoLogo -NoProfile -NonInteractive -ExecutionPolicy Bypass -File byname.ps1
