@echo off
setlocal
cd /d "%~dp0..\..\.." || exit /b 1
if not defined WIN_MSYS set "WIN_MSYS=C:\msys64"
set "native=ucrt64"
if /i "%PROCESSOR_ARCHITECTURE%"=="ARM64" set "native=clangarm64"
if /i "%PROCESSOR_ARCHITEW6432%"=="ARM64" set "native=clangarm64"
set "PATH=%WIN_MSYS%\%native%\bin;%LOCALAPPDATA%\WavoraVM\slang-2026.21-dxc-1.10.2611\bin;%PATH%"
if not defined OPTICS_GFX_D3D12_WARP set "OPTICS_GFX_D3D12_WARP=1"
set "WAVORA_SANDBOX=%CD%\target\desktop-sandbox"
if not exist "%WAVORA_SANDBOX%" mkdir "%WAVORA_SANDBOX%"
set "GST_REGISTRY_1_0=%WAVORA_SANDBOX%\registry.bin"
set "RUST_BACKTRACE=1"
if not defined WAVORA_PROFILE (
    set "WAVORA_PROFILE=debug"
    if exist "target\release\wavora.exe" set "WAVORA_PROFILE=release"
)
set "build=build"
if /i "%WAVORA_PROFILE%"=="release" (
    set "build=build-release"
) else if /i not "%WAVORA_PROFILE%"=="debug" (
    echo WAVORA_PROFILE must be debug or release.
    exit /b 2
)
set "sdk=%CD%\..\forma\workspace"
set "PATH=%sdk%\optics-local\%build%\libs\gfx;%sdk%\optics-local\%build%\libs\text;%PATH%"
set "PATH=%sdk%\portico-local\%build%\libs\window;%sdk%\portico-local\%build%\libs\render;%sdk%\portico-local\%build%\libs\ui;%sdk%\portico-local\%build%\libs\app;%PATH%"
set "exe=target\%WAVORA_PROFILE%\wavora.exe"
if not exist "%exe%" (
    echo Build Wavora first with ./run.sh task wavora release or ./run.sh task wavora build on Linux.
    exit /b 1
)
if /i "%~1"=="--check" (
    "%exe%" --version || exit /b 1
    "%exe%" --check-runtime || exit /b 1
    "%exe%" --check-graphics || exit /b 1
    exit /b 0
)
rem The decoder seek fixture consists of sample counters, not audible audio.
set "sample=%CD%\examples\lyrics\Coastline.flac"
if not exist "%sample%" (
    echo Missing desktop audio sample "%sample%". Sync the project again.
    exit /b 1
)
set "log=%CD%\target\desktop-%RANDOM%-%RANDOM%.log"
echo Desktop test log: "%log%"
"%exe%" "%sample%" >"%log%" 2>&1
set "result=%ERRORLEVEL%"
echo Exit code: %result% >>"%log%"
type "%log%"
if not "%result%"=="0" pause
exit /b %result%
