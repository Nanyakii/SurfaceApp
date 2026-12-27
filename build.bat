@echo off
setlocal
set "TC=%USERPROFILE%\.rustup\toolchains\stable-x86_64-pc-windows-gnu"
set "RUSTLIB_BIN=%TC%\lib\rustlib\x86_64-pc-windows-gnu\bin"
set "PATH=%TC%\bin;%RUSTLIB_BIN%;%USERPROFILE%\.cargo\bin;%PATH%"
if not exist "%TEMP%\llvm-dlltool.exe" copy /Y "%RUSTLIB_BIN%\llvm-ar.exe" "%TEMP%\llvm-dlltool.exe" >nul
set "RUSTFLAGS=-C dlltool=%TEMP%\llvm-dlltool.exe"

cargo rustc -j 2 -p surfaceapp-guardian --release --bin surfaceapp-guardian -- -C linker="%RUSTLIB_BIN%\rust-lld.exe" -C linker-flavor=ld.lld
if errorlevel 1 exit /b 1
cargo rustc -j 2 -p surfaceapp --release --bin surfaceapp -- -C linker="%RUSTLIB_BIN%\rust-lld.exe" -C linker-flavor=ld.lld
if errorlevel 1 exit /b 1

if not exist "..\SurfaceApp-v0.4.0" mkdir "..\SurfaceApp-v0.4.0"
copy /Y "target\release\surfaceapp-guardian.exe" "..\SurfaceApp-v0.4.0\surfaceapp-guardian.exe" >nul
copy /Y "target\release\surfaceapp.exe" "..\SurfaceApp-v0.4.0\surfaceapp.exe" >nul
echo Build completo em ..\SurfaceApp-v0.4.0\
