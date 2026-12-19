#requires -Version 7.4
# Синхронно от создания задания до подтверждённого буфера. Данные двух процессов
# перекрываются во времени. Значения из разных процессов не складывать.
param(
    [Parameter(Mandatory)][ValidatePattern('^[a-z0-9][a-z0-9-]{0,28}$')][string]$Run,
    [Parameter(Mandatory)][ValidatePattern('^[a-z0-9][a-z0-9-]{0,28}$')][string]$VerifiedRun,
    [ValidatePattern('^preview(-[a-z0-9]+)*$')][string]$Package = 'preview-parts',
    [switch]$Baseline
)
. "$PSScriptRoot/Environment.ps1"
. "$PSScriptRoot/Rust.ps1"
$env:CARGO_NET_OFFLINE = 'true'
$root = "$base/artifacts/m1/$Run"
if (Test-Path -LiteralPath $root) { throw 'Выберите новое имя прогона' }
$verification = "$base/artifacts/m1/$VerifiedRun"
$env:WUMO_QA_WORKER = "$base/artifacts/m1/$Package/wumo-render.exe"
$env:WUMO_QA_RING = "$qa/m0b/models/ring.stl"
$workerHash = Get-Fingerprint $env:WUMO_QA_WORKER
$modelHash = Get-Fingerprint $env:WUMO_QA_RING
if ($modelHash -ne '02898F1CE1D8C401A7FFCD3F1D28E55BBA1699D152ACD75F506128939914437D' -or
    !(Select-String -LiteralPath "$verification/binaries.log" -SimpleMatch "$Package/wumo-render.exe $workerHash" -Quiet) -or
    !(Select-String -LiteralPath "$verification/compare.log" -SimpleMatch 'ring-165904: различаются 0 из 262144 пикселей' -Quiet)) {
    throw 'До замеров сверьте этот рендер и эталонный кадр через Test-Streams.ps1.'
}
New-Item -ItemType Directory -Path $root | Out-Null
if ($Baseline) { $env:WUMO_QA_BASELINE = '1' } else { $env:WUMO_QA_BASELINE = $null }
"windows=$([Environment]::OSVersion.Version.Build)","light=65","baseline=$Baseline","ring.stl $modelHash","$Package/wumo-render.exe $workerHash" |
    Set-Content -LiteralPath "$root/inputs.log"
$env:WUMO_QA_STAGES = "$root/stages.csv"
cargo test --release --locked -p wumo-preview stages_for_ring -- --ignored --nocapture | Tee-Object -FilePath "$root/result.log"
$rows = Import-Csv -LiteralPath $env:WUMO_QA_STAGES
if ($rows.Count -ne 68 -or @($rows | Where-Object result -ne 'ok').Count) { throw 'Проверить все пробы' }
$stats = foreach ($action in 'open','turn') {
    $observed = @($rows | Where-Object { $_.action -eq $action -and [int]$_.run -gt 0 })
    if ($observed.Count -ne 30) { throw 'Не хватает измерений' }
    foreach ($field in $rows[0].PSObject.Properties.Name | Select-Object -Skip 3) {
        $sorted = @($observed | ForEach-Object { [double]::Parse($_.$field, [Globalization.CultureInfo]::InvariantCulture) } | Sort-Object)
        [pscustomobject]@{
            action=$action
            metric=$field
            median=($sorted[14]+$sorted[15])/2
            p95=$sorted[28]
            max=$sorted[29]
        }
    }
}
$stats | Export-Csv -LiteralPath "$root/stats.csv" -NoTypeInformation
$stats | Format-Table -AutoSize
