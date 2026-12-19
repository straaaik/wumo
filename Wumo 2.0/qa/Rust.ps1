$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
$base = (Resolve-Path -LiteralPath "$PSScriptRoot/..").Path
$tools = "$base\artifacts\tools"
if (Test-Path -LiteralPath "$tools\rust\bin\rustc.exe") {
    $env:PATH = "$tools\rust\bin;$env:PATH"
    $env:CARGO_HOME = "$tools\cargo-home"
}
if (Test-Path -LiteralPath "$tools\vc\bin\Hostx64\x64\link.exe") {
    $env:PATH = "$tools\vc\bin\Hostx64\x64;$env:PATH"
    $env:LIB = "$tools\vc\lib\x64;$tools\sdk\c\um\x64;$tools\sdk\c\ucrt\x64"
}
$env:TEMP = $env:TMP = "$base\target\tmp"
New-Item -ItemType Directory -Force -Path $env:TEMP | Out-Null
Set-Location -LiteralPath $base
$version = rustc -vV
if ($version -notcontains 'host: x86_64-pc-windows-msvc' -or $version -notcontains 'release: 1.100.1') {
    throw 'Требуется Rust 1.100.1 x86_64-pc-windows-msvc.'
}
