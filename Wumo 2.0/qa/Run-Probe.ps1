#requires -Version 7.4
param(
    [Parameter(Mandatory)][ValidatePattern('^[a-z0-9][a-z0-9-]{0,20}$')][string]$Run,
    [ValidateSet('generate','check','smoke','measure','rust','fresh','motion')][string]$Action = 'generate',
    [ValidateSet('git','work','package')][string[]]$Build = @('git','work','package'),
    [ValidatePattern('^[a-zA-Z0-9-]+$')][string]$Stand = 'win11-26300'
)
. "$PSScriptRoot/Environment.ps1"
$root = "$qa/$Run"
$fixtures = "$root/models"
$project = "$root/probe"
$app = "src/PixelThumbs.App/bin/Release/net10.0-windows"
if ($Action -in 'generate','rust','fresh') {
    New-Item -ItemType Directory -Force -Path $project | Out-Null
    Get-ChildItem -LiteralPath "$PSScriptRoot/Probe" -File | Copy-Item -Destination $project
    Copy-Item -LiteralPath "$root/git/Directory.Build.props","$root/git/NuGet.Config" -Destination $project
    dotnet build "$project/Probe.csproj" -m:1 --disable-build-servers -c Release "-p:Baseline=$root/git/$app"
}
$probe = "$project/bin/Release/net10.0-windows"
if ($Action -eq 'generate') {
    & "$probe/PixelThumbs.WorkerChecks.exe" generate $fixtures "$qa/f3d-data"
    Copy-Item -LiteralPath "$fixtures/manifest.json" -Destination "$root/manifest.json"
}
$manifest = Get-Content -LiteralPath "$root/manifest.json" -Raw | ConvertFrom-Json
$expected = Get-Content -LiteralPath "$PSScriptRoot/fixtures.json" -Raw | ConvertFrom-Json
if (Compare-Object $expected $manifest -Property Id,Path,Format,Bytes,Source,Sha256,Expected,Facets -CaseSensitive) {
    throw 'Корпус отличается от qa/fixtures.json. Проверьте происхождение и версию генератора.'
}
foreach ($item in $manifest) {
    if ((Get-Fingerprint "$fixtures/$($item.Path)") -ne $item.Sha256) { throw "Нарушена целостность $($item.Id)" }
}
$models = $manifest | Where-Object Expected -NE 'history' | Group-Object Format
if ($models.Count -ne 17) { throw 'Неполный каталог' }
foreach ($model in $models) {
    if ('image' -notin $model.Group.Expected -or 'error' -notin $model.Group.Expected) { throw $model.Name }
}
if ($Action -eq 'generate') { "Проверено записей: $($manifest.Count)"; return }
if ($Action -eq 'rust') {
    $out = "$root/rust/$Stand"
    New-Item -ItemType Directory -Force -Path $out | Out-Null
    & "$probe/PixelThumbs.WorkerChecks.exe" rust "$base/target/release/wumo-render.exe" $fixtures "$root/git/$Stand" $out |
        Tee-Object -FilePath "$out/compare.log"
    return
}
$failed = @()
foreach ($kind in $Build) {
    $source = if ($kind -eq 'package') { "$root/package" } else { "$root/$kind/$app" }
    $dir = "$root/$kind/$Stand"
    # Не подменяем штатную проверку и не загружаем Core другой сборки.
    $exe = "$root/host-$kind"
    New-Item -ItemType Directory -Force -Path $dir,$exe | Out-Null
    foreach ($file in 'PixelThumbs.exe','PixelThumbs.dll','PixelThumbs.deps.json','PixelThumbs.runtimeconfig.json','PixelThumbs.Core.dll','zstd.dll') {
        Copy-Item -LiteralPath "$source/$file" -Destination $exe
    }
    if ($Action -eq 'check' -and !(Test-Path -LiteralPath "$exe/f3d")) {
        Copy-Item -LiteralPath "$source/f3d" -Destination "$exe/f3d" -Recurse
    }
    Get-ChildItem -LiteralPath $probe -Filter 'PixelThumbs.WorkerChecks.*' | Copy-Item -Destination $exe
    $env:PIXELTHUMBS_DATA_DIR = "$dir/profile"
    $env:TEMP = $env:TMP = "$dir/tmp"
    New-Item -ItemType Directory -Force -Path $env:PIXELTHUMBS_DATA_DIR,$env:TEMP | Out-Null
    $PSNativeCommandUseErrorActionPreference = $false
    $repeats = if ($Action -eq 'fresh') { 3 } else { 1 }
    foreach ($attempt in 1..$repeats) {
        & "$exe/PixelThumbs.WorkerChecks.exe" $Action $kind $Stand $fixtures $dir $attempt |
            Tee-Object -FilePath "$dir/$Action.log" -Append
        if ($LASTEXITCODE) { $failed += $kind }
    }
    $PSNativeCommandUseErrorActionPreference = $true
}
if ($failed.Count) { throw "Не прошли проверки $Action в $failed" }
