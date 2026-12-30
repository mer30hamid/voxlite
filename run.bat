@echo off
rem Start tinyasr-farsi-api from a release bundle (Windows).
rem Needs Python 3.11+ and ffmpeg in PATH. No Rust, no build.
cd /d "%~dp0"
set "TINYASR_LIB=%CD%\lib\tinyasr.dll"
if not defined MODEL_DIR set "MODEL_DIR=%CD%\models"
python tinyasr_farsi_api.py %*
