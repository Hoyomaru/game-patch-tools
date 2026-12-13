@echo off
rem Shoji Check: starts the windowless exe next to this file (see owned-start.ps1).
rem For git installs it first builds the Rust server with cargo when cargo is available.
rem Release ZIP installs can open the exe (or the desktop shortcut) directly instead.
powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%~dp0owned-start.ps1"
