@echo off
if not exist "%~dp0installer.ps1" (
  echo Extrais d'abord tout le dossier : clic droit sur le fichier zip, puis Extraire tout.
  pause
  exit /b 1
)
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0installer.ps1" -Desinstaller
echo.
pause
