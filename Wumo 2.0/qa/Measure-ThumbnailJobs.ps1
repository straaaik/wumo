#requires -Version 7.4
# Фоновая проба только на двух синтетических STL, без COM, окон и регистрации.
param(
    [Parameter(Mandatory)][ValidatePattern('^[a-z0-9][a-z0-9-]{0,28}$')][string]$Run,
    [ValidatePattern('^[a-z0-9][a-z0-9-]{0,28}$')][string]$VerifiedRun = 'box-reg01',
    [ValidatePattern('^preview(-[a-z0-9]+)*$')][string]$Package = 'preview-guard',
    [switch]$Rotation
)
. "$PSScriptRoot/Rust.ps1"
$env:CARGO_NET_OFFLINE='true'
$root="$base/artifacts/m1/$Run"
if (Test-Path -LiteralPath $root) { throw 'Выберите новое имя прогона' }
$env:WUMO_QA_MODELS="$base/artifacts/rust-qa/m0b/models"
$env:WUMO_QA_WORKER="$base/artifacts/m1/$Package/wumo-render.exe"
$env:WUMO_QA_REFERENCE="$base/artifacts/m1/$VerifiedRun"
$env:WUMO_QA_OUT=$root
$hash=(Get-FileHash -LiteralPath $env:WUMO_QA_WORKER).Hash
$reference=$env:WUMO_QA_REFERENCE
if (!(Select-String -LiteralPath "$reference/binaries.log" -SimpleMatch "$Package/wumo-render.exe $hash" -Quiet)) {
    throw 'Сначала подтвердите рендер через Test-Streams.ps1'
}
$cases = @(
    @('ring.stl','165904','02898F1CE1D8C401A7FFCD3F1D28E55BBA1699D152ACD75F506128939914437D'),
    @('cancel.stl','1394400','9A4AC89BAF93A8E60FD2FF5FB3CABB75A0E81AEA59E32C4ABA28082FA66EE479')
)
$inputs = foreach($case in $cases) {
    $file,$count,$sha=$case
    if ((Get-FileHash -LiteralPath "$env:WUMO_QA_MODELS/$file").Hash -ne $sha -or
        !(Select-String -LiteralPath "$reference/compare.log" -SimpleMatch "ring-${count}: различаются 0 из 262144 пикселей" -Quiet)) {
        throw "Нет проверенного входа и кадра $file"
    }
    "$file $sha"
    "ring-$count.png $((Get-FileHash -LiteralPath "$reference/ring-$count.png").Hash)"
}
function Get-SchemeId {
    $line = powercfg.exe /getactivescheme
    [regex]::Match(($line -join ' '),'[a-fA-F0-9-]{36}').Value
}
$scheme = Get-SchemeId
if (!$scheme) { throw 'Не удалось определить схему питания' }
$mode = if ($Rotation) {'rotation_session'} else {'new_process'}
New-Item -ItemType Directory -Path $root | Out-Null
"windows=$([Environment]::OSVersion.Version.Build) cpu_threads=$([Environment]::ProcessorCount) power=$scheme",
"view=512x512 yaw=0 pitch=90 zoom=100 light=0 margin=12 color=75f2bf cpu=$mode",
"$Package/wumo-render.exe $hash",$inputs | Set-Content -LiteralPath "$root/inputs.log" -Encoding utf8
if ($Rotation) {
    cargo test --locked --release -p wumo-preview rotation_resources -- --ignored --nocapture |
        Tee-Object -FilePath "$root/result.log"
    if ((Get-SchemeId) -ne $scheme) { throw 'Изменилась схема питания' }
    if (!(Select-String -LiteralPath "$root/result.log" -SimpleMatch 'PASS sessions=68 returns=68 active=0' -Quiet)) {
        throw 'Не завершена проверка сессий вращения'
    }
    & "$PSScriptRoot/RotationStats.ps1" -Run $Run
    return
}
cargo test --locked --release -p wumo-preview independent_thumbnail_jobs -- --ignored --nocapture |
    Tee-Object -FilePath "$root/result.log"
if ((Get-SchemeId) -ne $scheme) { throw 'Изменилась схема питания' }
$jobs = Import-Csv -LiteralPath "$root/workers.csv"
$groups = Import-Csv -LiteralPath "$root/groups.csv"
if ($jobs.Count -ne 462 -or $groups.Count -ne 198 -or @($jobs | Where-Object status -ne 'ok').Count -or
    @($groups | Where-Object {
        [int]$_.failed -or [int]$_.sample_errors -or ![int]$_.samples -or [int]$_.active -ne [int]$_.width
    }).Count) {
    throw 'Ошибки или неполный набор измерений, см. CSV'
}
$summary = foreach ($group in ($groups | Group-Object -Property model,width)) {
    $data = @($group.Group | Where-Object { [int]$_.run -gt 0 })
    if ($data.Count -ne 30 -or $group.Count -ne 33) { throw 'Недостаточно повторов' }
    foreach ($metric in 'private_bytes','working_bytes','peak_sum_bytes','cpu_us','slowest_us','active') {
        $sorted=@($data | ForEach-Object {[long]$_.$metric} | Sort-Object)
        [pscustomobject]@{
            model=$data[0].model
            width=$data[0].width
            metric=$metric
            median=($sorted[14]+$sorted[15])/2
            p95=$sorted[28]
            max=$sorted[29]
        }
    }
}
$summary | Export-Csv -LiteralPath "$root/stats.csv" -NoTypeInformation
$summary | Format-Table -AutoSize
"PASS groups=198 workers=462 errors=0"
