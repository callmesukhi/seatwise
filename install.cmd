@echo off
setlocal
if not defined LOCALAPPDATA exit /b 1
if not exist "%~dp0REVISION" goto failed
set "bin=%LOCALAPPDATA%\Seatwise\bin"
if not exist "%bin%\" mkdir "%bin%" || goto failed
"%~dp0seatwise.exe" --version || goto failed
set "sourceFile=%~dp0seatwise.exe"
powershell.exe -NoProfile -NonInteractive -Command "$ErrorActionPreference='Stop'; [IO.File]::Copy($env:sourceFile, (Join-Path $env:bin 'seatwise.exe'), $false)"
if errorlevel 1 goto failed
echo Installed in "%bin%". Add this folder to your user PATH.
exit /b 0
:failed
echo Installation failed. Use a verified archive and move any existing installation aside. 1>&2
exit /b 1
