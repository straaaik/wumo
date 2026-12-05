@echo off
setlocal
title Wumo Dev

set "PIXELTHUMBS_DATA_DIR=%LOCALAPPDATA%\Wumo-Dev"
set "PIXELTHUMBS_DEV=1"
if exist "%USERPROFILE%\.dotnet\dotnet.exe" (
    set "DOTNET_ROOT=%USERPROFILE%\.dotnet"
    set "PATH=%USERPROFILE%\.dotnet;%PATH%"
)

pushd "%~dp0.." || exit /b 1
dotnet watch --project "src\PixelThumbs.App\PixelThumbs.App.csproj" --no-hot-reload %*
set "wumoExitCode=%ERRORLEVEL%"
popd
if not "%wumoExitCode%"=="0" pause
exit /b %wumoExitCode%
