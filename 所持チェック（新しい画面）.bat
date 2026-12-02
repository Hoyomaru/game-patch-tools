@echo off
rem Shoji check (web UI) launcher
start "" powershell.exe -NoProfile -ExecutionPolicy Bypass -STA -WindowStyle Hidden -File "%~dp0owned-web.ps1"
