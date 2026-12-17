@echo off
rem Bibliothek - Windows-Testinstallation. Doppelklick startet den Installer (fragt nach Administratorrechten).
rem Optionen werden durchgereicht, z. B.:  Install-Windows.cmd -InstallDir D:\Bibliothek -HttpPort 8081
setlocal
cd /d "%~dp0"
powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%~dp0windows\Install-Bibliothek.ps1" %*
set RC=%ERRORLEVEL%
echo.
if not "%RC%"=="0" echo Der Installer meldete einen Fehler (Code %RC%). Ablaufprotokoll: %TEMP%\bibliothek-install.log
pause
exit /b %RC%
