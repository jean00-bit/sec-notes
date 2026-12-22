@echo off
setlocal
cd /d "%~dp0"
echo Sec Notes 1.3.3 - testes e instalador Windows x64
where cargo >nul 2>&1 || goto :rust
where node >nul 2>&1 || goto :node
where npx >nul 2>&1 || goto :node
node --test tests/preferences.test.cjs tests/sync.test.cjs || goto :erro
cargo test --release --locked --lib --features tauri/custom-protocol || goto :erro
call npx --yes @tauri-apps/cli@2.13.0 build --ci --target x86_64-pc-windows-msvc --bundles nsis -- --locked
if errorlevel 1 goto :erro
set "OUT=target\x86_64-pc-windows-msvc\release\bundle\nsis"
if not exist "%OUT%\Sec Notes_1.3.3_x64-setup.exe" goto :erro
echo Instalador gerado em "%OUT%".
start "" explorer.exe "%CD%\%OUT%"
exit /b 0
:rust
echo Instale Rust stable x64 MSVC e o Visual Studio Build Tools com C++ e Windows SDK.
goto :erro
:node
echo Instale o Node.js LTS com npm e npx.
:erro
echo Compilacao interrompida. Confira as mensagens acima.
pause
exit /b 1
