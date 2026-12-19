#requires -Version 7.4
# Сопоставление от запроса до буфера, без окна, горячих клавиш и системной интеграции.
param(
    [Parameter(Mandatory)][ValidatePattern('^[a-z0-9][a-z0-9-]{0,28}$')][string]$Run,
    [Parameter(Mandatory)][ValidatePattern('^[a-z0-9][a-z0-9-]{0,28}$')][string]$VerifiedRun,
    [ValidatePattern('^preview(-[a-z0-9]+)*$')][string]$Package = 'preview-parts',
    [ValidatePattern('^preview(-[a-z0-9]+)*$')][string]$PreviousPackage,
    [ValidateSet('0','65')][string]$Light = '0'
)
. "$PSScriptRoot/Environment.ps1"
. "$PSScriptRoot/Rust.ps1"
$env:CARGO_NET_OFFLINE = 'true'
$root = "$base/artifacts/m1/$Run"
if (Test-Path -LiteralPath $root) { throw 'Выберите новое имя прогона' }
$verification = "$base/artifacts/m1/$VerifiedRun"
$worker = "$base/artifacts/m1/$Package/wumo-render.exe"
$workerHash = Get-Fingerprint $worker
if (!$PreviousPackage -and $Light -ne '0') { throw 'Программа M0 использует свет 0%. Для 65% укажите второй рендер Rust.' }
$stand = "win11-$([Environment]::OSVersion.Version.Build)"
if ([Environment]::OSVersion.Version.Build -lt 22000) { $stand = "win10-$([Environment]::OSVersion.Version.Build)" }
$fixtures = "$qa/m0b/models"
$model = "$fixtures/ring.stl"
$modelHash = Get-Fingerprint $model
if ($modelHash -ne '02898F1CE1D8C401A7FFCD3F1D28E55BBA1699D152ACD75F506128939914437D' -or
    !(Select-String -LiteralPath "$verification/binaries.log" -SimpleMatch "$Package/wumo-render.exe $workerHash" -Quiet) -or
    !(Select-String -LiteralPath "$verification/compare.log" -SimpleMatch 'ring-165904: различаются 0 из 262144 пикселей' -Quiet)) {
    throw 'До замеров сверьте этот рендер и эталонный кадр через Test-Streams.ps1.'
}
cargo build --locked --release -p wumo-preview --example measure
$rust = "$base/target/release/examples/measure.exe"
$hostDir = "$root/host"
New-Item -ItemType Directory -Path $hostDir | Out-Null
"stand=$stand","light=$Light","ring.stl $modelHash","$Package/wumo-render.exe $workerHash","measure.exe $(Get-Fingerprint $rust)" |
    Set-Content -LiteralPath "$root/inputs.log"
$order = 'a-git','a-rust','b-rust','b-git'
if ($PreviousPackage) {
    $previous = "$base/artifacts/m1/$PreviousPackage/wumo-render.exe"
    $previousHash = Get-Fingerprint $previous
    if ($workerHash -eq $previousHash -or
        !(Select-String -LiteralPath "$verification/binaries.log" -SimpleMatch "$PreviousPackage/wumo-render.exe $previousHash" -Quiet) -or
        @(Select-String -LiteralPath "$verification/preview.log" -SimpleMatch 'equal_frames=24').Count -ne 3) {
        throw 'Для двух версий Rust предварительно сравните 72 кадра с помощью Test-Streams.ps1 -PreviousPackage.'
    }
    "$PreviousPackage/wumo-render.exe $previousHash" | Add-Content -LiteralPath "$root/inputs.log"
    $order = 'a-before','a-after','b-after','b-before'
} else {
    # Только копии готовых файлов M0. Не переиспользуем профили, временные папки и журналы.
    foreach ($file in Get-ChildItem -LiteralPath "$qa/m0b/host-git" -File) {
        if ($file.Extension -notin '.dll','.exe','.json') { continue }
        Copy-Item -LiteralPath $file.FullName -Destination $hostDir
        "$($file.Name) $(Get-Fingerprint "$hostDir/$($file.Name)")" | Add-Content -LiteralPath "$root/inputs.log"
    }
    if ((Get-Fingerprint "$hostDir/PixelThumbs.Core.dll") -ne '3221C078F88238A55C29903FF30A987BE75201F5142D6F792502D56A0F3751D4' -or
        (Get-Fingerprint "$hostDir/PixelThumbs.dll") -ne '6E23163C5A769F99328F62F71B616C912BD6AA732BB4412C213ADFC36CECAF1D' -or
        (Get-Fingerprint "$hostDir/PixelThumbs.WorkerChecks.dll") -ne 'F272390AFC4E58B5D382D29CFE0E690BF911B9680C630A057A34CF8C6438D191') {
        throw 'Изменился состав эталонного стенда M0'
    }
}
$power = powercfg.exe /getactivescheme
$power | Add-Content -LiteralPath "$root/inputs.log"
function Get-PreviewStatistic([double[]]$Values, [switch]$Tail) {
    $sorted = @($Values | Sort-Object)
    if ($Tail) { return $sorted[[math]::Ceiling(0.95 * $sorted.Count)-1] }
    $mid = [int][math]::Floor($sorted.Count/2)
    if ($sorted.Count % 2) { return $sorted[$mid] }
    return ($sorted[$mid-1]+$sorted[$mid])/2
}
$failed = @()
$summary = foreach ($series in $order) {
    $out = "$root/$series"
    $env:PIXELTHUMBS_DATA_DIR = "$out/profile"
    $env:TEMP = $env:TMP = "$out/tmp"
    New-Item -ItemType Directory -Path $env:PIXELTHUMBS_DATA_DIR,$env:TEMP | Out-Null
    $PSNativeCommandUseErrorActionPreference = $false
    if ($series.EndsWith('git')) {
        foreach ($action in 'measure','motion') {
            & "$hostDir/PixelThumbs.WorkerChecks.exe" $action git $stand $fixtures $out |
                Set-Content -LiteralPath "$out/$action.log"
            if ($LASTEXITCODE) { $failed += "$series/$action" }
        }
    } else {
        $binary = if ($series.EndsWith('before')) { $previous } else { $worker }
        & $rust $binary $model $out $Light | Set-Content -LiteralPath "$out/measure.log"
        if ($LASTEXITCODE) { $failed += $series }
    }
    $PSNativeCommandUseErrorActionPreference = $true
    $samples = @(Import-Csv -LiteralPath "$out/samples.csv","$out/motion.csv")
    foreach ($test in 'first-buffer','first-turn','motion') {
        $all = @($samples | Where-Object test -EQ $test)
        $warm = @($all | Where-Object { [int]$_.run -gt 0 })
        $errors = @($all | Where-Object result -NE 'ok').Count
        if ($test -ne 'motion' -and ($all.run -join ',') -ne ((-3..30) -join ',')) { $errors++ }
        if ($warm.Count -lt 30) { $errors++ }
        if ($errors) { $failed += "$series/$test" }
        [pscustomobject]@{
            series=$series
            test=$test
            attempts=$warm.Count
            failed=$errors
            median_ms=if (!$errors) { Get-PreviewStatistic $warm.total_ms }
            p95_ms=if (!$errors) { Get-PreviewStatistic $warm.total_ms -Tail }
        }
    }
    if ($power -ne (powercfg.exe /getactivescheme)) { throw 'Во время измерения изменилась схема питания' }
}
$summary | Export-Csv -LiteralPath "$root/summary.csv" -NoTypeInformation
$summary | Format-Table -AutoSize
if ($failed.Count) { throw "Неполные серии или ошибки в $failed" }
