@echo off
cd /d "%~dp0"
framebind-gallery-desktop.exe 2> log.txt
echo The program ended with %ERRORLEVEL%. The log is in log.txt.
pause
