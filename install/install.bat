@echo off
cd /d "%~dp0"
rem Windows ships a "python" stand-in that only opens the Store, so `where python` alone is not proof: run it.
set "PY="
python -c "import sys" >nul 2>nul
if not errorlevel 1 set "PY=python"
if not defined PY (
  py -3 -c "import sys" >nul 2>nul
  if not errorlevel 1 set "PY=py -3"
)
if not defined PY (
  echo Python is not installed. Get it from https://www.python.org/downloads/ ^(tick "Add python.exe to PATH"^), then run this again.
  pause
  exit /b 1
)
%PY% "%~dp0..\python\install.py" %*
set "CODE=%errorlevel%"
echo.
pause
exit /b %CODE%
