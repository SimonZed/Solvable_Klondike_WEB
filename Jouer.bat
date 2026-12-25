@echo off
rem Runs the game in the browser, on this computer only.
rem Compiles the small server tools\serve.rs once, then shows the dist folder.
rem Needs Rust, and the site built with trunk build. Closing this window stops the game.
cd /d "%~dp0"
if not exist target mkdir target
if not exist target\serve.exe rustc -O tools\serve.rs -o target\serve.exe
if errorlevel 1 goto end
target\serve.exe
:end
pause
