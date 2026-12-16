@echo off
rem Starts Drishti (builds it first if needed). It runs from the tray.
cd /d "%~dp0"
if not exist "target\release\drishti.exe" cargo build --release
start "" "target\release\drishti.exe"
