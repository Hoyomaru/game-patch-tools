@echo off
rem Shoji check launcher (opens the web UI in an Edge app window)
start "" powershell.exe -NoProfile -ExecutionPolicy Bypass -STA -WindowStyle Hidden -File "%~dp0owned-web.ps1"
