# Выполнять в отдельном pwsh. Переменные действуют только в нём и дочерних процессах.
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
$base = (Resolve-Path -LiteralPath "$PSScriptRoot/..").Path
$legacy = (Resolve-Path -LiteralPath "$base/../Wumo 1.0").Path
$qa = "$base/artifacts/rust-qa"
$env:DOTNET_ROOT = if (Test-Path -LiteralPath "$env:USERPROFILE/.dotnet/dotnet.exe") {
    "$env:USERPROFILE\.dotnet"
} else { Split-Path -Parent (Get-Command dotnet.exe).Source }
$env:PATH = "$env:DOTNET_ROOT;$env:PATH"
$env:DOTNET_CLI_HOME = "$qa/dotnet"
$env:DOTNET_CLI_TELEMETRY_OPTOUT = '1'
$env:DOTNET_GENERATE_ASPNET_CERTIFICATE = 'false'
$env:DOTNET_ADD_GLOBAL_TOOLS_TO_PATH = 'false'
$env:DOTNET_NOLOGO = '1'
$env:DOTNET_CLI_WORKLOAD_UPDATE_NOTIFY_DISABLE = 'true'
$env:NUGET_PACKAGES = "$qa/nuget"
$env:TEMP = $env:TMP = "$qa/tmp"
New-Item -ItemType Directory -Force -Path $env:TEMP | Out-Null
if ((dotnet --version) -notlike '10.*') { throw 'Для сравнения нужен SDK .NET 10.' }
function Get-Fingerprint([string]$Path) {
    (Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash
}
function Get-Inventory([string]$Root) {
    Get-ChildItem -LiteralPath $Root -File -Recurse -Force | Sort-Object FullName | ForEach-Object {
        [pscustomobject]@{
            path = [IO.Path]::GetRelativePath($Root, $_.FullName).Replace('\','/')
            bytes = $_.Length
            sha256 = Get-Fingerprint $_.FullName
        }
    }
}
