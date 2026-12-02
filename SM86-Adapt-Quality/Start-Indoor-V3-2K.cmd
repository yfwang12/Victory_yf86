@echo off
setlocal
call "%~dp0Start-SM86-Adapt.cmd" -Res 1440 -Dlss performance -IndoorReflections -SyncMaterialDepth -V3Adapt %*
exit /b %errorlevel%
