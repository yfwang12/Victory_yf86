@echo off
setlocal
call "%~dp0Start-SM86-Adapt.cmd" -Res 4k -Dlss quality -IndoorReflections -LimitResolvedReflections -SyncMaterialDepth -V3Adapt %*
exit /b %errorlevel%
