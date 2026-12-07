@echo off
rem Shoji check launcher. Builds the windowless launcher exe (first run / after an update) and starts it.
rem Next time, open the exe (or the desktop shortcut) instead: no terminal window appears.
powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%~dp0owned-launcher.ps1"
