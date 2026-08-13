@echo off
setlocal

set "VCVARS=C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools\VC\Auxiliary\Build\vcvars64.bat"

if exist "%VCVARS%" goto msvc_found
echo [osu-hub] Khong tim thay Visual Studio Build Tools: 1>&2
echo %VCVARS% 1>&2
exit /b 1

:msvc_found
call "%VCVARS%" >nul
if not errorlevel 1 goto msvc_ready
echo [osu-hub] Khong the khoi tao moi truong MSVC x64. 1>&2
exit /b 1

:msvc_ready
if defined INCLUDE goto include_ready
echo [osu-hub] MSVC da chay nhung bien INCLUDE van trong. 1>&2
exit /b 1

:include_ready
call "%~dp0..\node_modules\.bin\tauri.cmd" %*
exit /b %errorlevel%
