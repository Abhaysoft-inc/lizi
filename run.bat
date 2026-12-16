@echo off
rem Starts Lizi (builds it first if needed). It runs from the tray.
cd /d "%~dp0"
if not exist "target\release\lizi.exe" cargo build --release
start "" "target\release\lizi.exe"
