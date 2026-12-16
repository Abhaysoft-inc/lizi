@echo off
rem One-time setup: pulls models, downloads whisper.cpp + model, builds the app.
cd /d "%~dp0"
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0setup.ps1"
pause
