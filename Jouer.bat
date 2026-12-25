@echo off
rem Lance le jeu dans le navigateur, sur cet ordinateur seulement.
rem Compile une seule fois le petit serveur tools\serve.rs, puis montre le dossier dist.
rem Demande : Rust installe. Fermer cette fenetre arrete le jeu.
cd /d "%~dp0"
if not exist target mkdir target
if not exist target\serve.exe rustc -O tools\serve.rs -o target\serve.exe
if errorlevel 1 goto erreur
target\serve.exe
:erreur
pause
