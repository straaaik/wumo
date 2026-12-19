# Повтор тестов без пересборки. Сохраняем неудачные попытки отдельно.
param([Parameter(Mandatory)][ValidatePattern('^[a-z0-9][a-z0-9-]{0,20}$')][string]$Run)
. "$PSScriptRoot/Environment.ps1"
$root = "$qa/$Run"
$env:PIXELTHUMBS_DATA_DIR = "$root/profile"
$env:TEMP = $env:TMP = "$root/tmp"
# Независимый каталог публикации. Связь с содержимым Setup проверяется отдельно.
if (!(Test-Path -LiteralPath "$root/package")) {
    Copy-Item -LiteralPath "$legacy/artifacts/wumo-1.1.0" -Destination "$root/package" -Recurse
}
Get-Inventory "$root/package" | Export-Csv -NoTypeInformation -LiteralPath "$root/package-output.csv"
(Get-Item -LiteralPath "$root/package/PixelThumbs.dll").VersionInfo.ProductVersion |
    Set-Content -LiteralPath "$root/package-version.txt"
$report = "$root/checks-$(Get-Date -Format yyyyMMdd-HHmmss)"
New-Item -ItemType Directory -Path $report | Out-Null
$failed = @()
foreach ($kind in 'git','work') {
    Push-Location -LiteralPath "$root/$kind/src/PixelThumbs.App/bin/Release/net10.0-windows"
    try {
        $PSNativeCommandUseErrorActionPreference = $false
        & '.\PixelThumbs.RenderChecks.exe' --worker --metrics 2>&1 | Tee-Object -FilePath "$report/$kind-render.log"
        if ($LASTEXITCODE) { $failed += "$kind-render" }
        & '.\PixelThumbs.WorkerChecks.exe' 2>&1 | Tee-Object -FilePath "$report/$kind-worker.log"
        if ($LASTEXITCODE) { $failed += "$kind-worker" }
    } finally { Pop-Location }
}
if ($failed.Count) { throw "Ошибки $failed. См. $report" }
