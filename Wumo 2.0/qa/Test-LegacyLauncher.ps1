#requires -Version 7.4
# По умолчанию читаем только метаданные. Перенаправление проверять на ВМ.
param(
    [Parameter(Mandatory)][ValidatePattern('^[a-z0-9][a-z0-9-]{0,28}$')][string]$Run,
    [switch]$IsolatedRedirect
)
. "$PSScriptRoot/Environment.ps1"
. "$PSScriptRoot/Rust.ps1"
$env:CARGO_NET_OFFLINE = 'true'
$root = "$base\artifacts\m1\$Run"
if (Test-Path -LiteralPath $root) { throw 'Выберите новое имя прогона' }
$legacyDll = "$qa\m0b\git\src\PixelThumbs.App\bin\Release\net10.0-windows\PixelThumbs.dll"
$version = (Get-Item -LiteralPath $legacyDll).VersionInfo
if ($version.ProductName -cne 'PixelThumbs' -or $version.ProductVersion -cnotmatch '^1\.1\.0\+pt\.([0-9]+)(\.|$)') {
    throw 'Требуется исходная 1.1.0 со стенда M0'
}
$next = [long]$Matches[1] + 1
$rc = "$tools\cpp\c\bin\10.0.26100.0\x64\rc.exe"
if (!(Test-Path -LiteralPath $rc)) { $rc = (Get-Command rc.exe).Source }
New-Item -ItemType Directory -Path "$root\probe" | Out-Null
Copy-Item -LiteralPath "$PSScriptRoot/LauncherProbe/LauncherProbe.csproj","$PSScriptRoot/LauncherProbe/Program.cs","$qa/m0b/git/NuGet.Config" -Destination "$root\probe"
dotnet build "$root/probe/LauncherProbe.csproj" --configfile "$root/probe/NuGet.Config" -m:1 --disable-build-servers -c Release
cargo test --locked -p wumo-core --example launch_probe
cargo rustc --release --locked -p wumo-core --example launch_probe -- -C target-feature=+crt-static
$launcher = "$base\target\release\examples\launch_probe.exe"
& "$PSScriptRoot/Test-M1Imports.ps1" -Binary $launcher
$template = Get-Content -LiteralPath "$PSScriptRoot/LauncherProbe/version.rc" -Raw
foreach ($case in 'valid','bad-version','bad-name','no-exe','no-dll') {
    $dir = "$root\$case"
    New-Item -ItemType Directory -Path $dir | Out-Null
    if ($case -ne 'no-exe') {
        Copy-Item -LiteralPath $launcher -Destination "$dir\PixelThumbs.exe"
    }
    if ($case -eq 'no-dll') { continue }
    $name = if ($case -eq 'bad-name') { 'Invalid' } else { 'PixelThumbs' }
    $stamp = if ($case -eq 'bad-version') { '2.0.0+pt.x' } else { "2.0.0+pt.$next.m1" }
    $template.Replace('@PRODUCT@',$name).Replace('@VERSION@',$stamp) |
        Set-Content -LiteralPath "$dir\version.rc" -Encoding ascii
    & $rc /nologo /fo "$dir\version.res" "$dir\version.rc"
    & link.exe /NOLOGO /DLL /NOENTRY /NODEFAULTLIB /MACHINE:X64 "/OUT:$dir\PixelThumbs.dll" "$dir\version.res"
}
$client = "$root\probe\bin\Release\net10.0\LauncherProbe.dll"
foreach ($path in $legacyDll,$client,"$root\valid\PixelThumbs.exe","$root\valid\PixelThumbs.dll") {
    "$([IO.Path]::GetRelativePath($base,$path)) $(Get-Fingerprint $path)" | Add-Content -LiteralPath "$root/inputs.log"
}
$mode = if ($IsolatedRedirect) { 'isolated-redirect' } else { 'metadata' }
$env:PIXELTHUMBS_DATA_DIR = "$root\synthetic-profile"
# В статическом инициализаторе 1.1.0 читаются атрибуты сборки с типами WPF.
# Конфигурация нужна только клиенту сравнения. Главная программа 1.x не вызывается.
$runtime = [IO.Path]::ChangeExtension($legacyDll, 'runtimeconfig.json')
$lines = @(dotnet exec --runtimeconfig $runtime $client $legacyDll $root $mode | Tee-Object -FilePath "$root/trace.log")
$lines
if (!($lines -match "^PASS MIG-03 metadata legacy=[0-9]+ native=$next negative=10 x64=true clr=false$")) {
    throw 'Нет результата сверки версии 1.1.0'
}
if ($IsolatedRedirect) {
    foreach ($action in 'OpenSettings','Background','Restart') {
        if ($lines -notcontains "PASS MIG-03 redirect action=$action") { throw "Нет ответа для $action" }
    }
} elseif (Test-Path -LiteralPath "$root\synthetic-profile") {
    throw 'Проверка метаданных не должна создавать профиль'
}
