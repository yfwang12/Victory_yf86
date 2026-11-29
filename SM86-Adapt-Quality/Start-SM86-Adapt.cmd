@echo off
setlocal
powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%~dp0play-existing-sm86.ps1" %*
set "play_result=%errorlevel%"
if not "%play_result%"=="0" pause
exit /b %play_result%
