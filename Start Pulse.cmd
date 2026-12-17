@echo off
cd /d "%~dp0"
if not exist "node_modules\electron\dist\electron.exe" (
  echo Pulse dependencies are not installed.
  echo Run: npm install
  pause
  exit /b 1
)
npm start
