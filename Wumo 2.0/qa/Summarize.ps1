param(
    [Parameter(Mandatory)][ValidatePattern('^[a-z0-9][a-z0-9-]{0,20}$')][string]$Run,
    [ValidatePattern('^[a-zA-Z0-9-]+$')][string]$Stand = 'win11-26300'
)
$ErrorActionPreference = 'Stop'
$root = "$PSScriptRoot/../artifacts/rust-qa/$Run"
function Get-Quantile([double[]]$Values, [double]$P) {
    $sorted = @($Values | Sort-Object)
    if (!$sorted.Count) { return }
    if ($P -eq 0.5 -and $sorted.Count % 2 -eq 0) {
        return ($sorted[$sorted.Count/2-1] + $sorted[$sorted.Count/2]) / 2
    }
    $sorted[[math]::Ceiling($P*$sorted.Count)-1]
}
$rows = foreach ($build in 'git','work','package') {
    $file = "$root/$build/$Stand/samples.csv"
    $samples = Import-Csv -LiteralPath $file
    foreach ($test in 'thumbnail','first-buffer','first-turn') {
        $series = @($samples | Where-Object test -EQ $test)
        if (($series.run -join ',') -ne ((-3..30) -join ',')) { throw "Неполный ряд $build/$test" }
        $warm = @($series | Where-Object { [int]$_.run -gt 0 })
        $failures = @($warm | Where-Object result -NE 'ok').Count
        # Задержка до результата неопределена при сбое. Оставляем весь ряд для разбора.
        [pscustomobject]@{
            build = $build
            test = $test
            cache = $warm[0].cache
            attempts = $warm.Count
            failed = $failures
            preflight_errors = @($series | Where-Object { [int]$_.run -le 0 -and $_.result -ne 'ok' }).Count
            median_ms = if (!$failures) { Get-Quantile $warm.total_ms 0.5 }
            p95_ms = if (!$failures) { Get-Quantile $warm.total_ms 0.95 }
            median_peak_job_mib = if (!$failures -and $test -eq 'thumbnail') { Get-Quantile $warm.peak_job_mib 0.5 }
        }
    }
}
$rows | Export-Csv -LiteralPath "$root/$Stand-summary.csv" -NoTypeInformation
$rows | Format-Table -AutoSize
$extra = foreach ($build in 'git','work','package') {
    $folder = "$root/$build/$Stand"
    if (!(Test-Path -LiteralPath "$folder/fresh-1.csv")) { continue }
    $cold = foreach ($i in 1..3) { Import-Csv -LiteralPath "$folder/fresh-$i.csv" }
    foreach ($test in 'thumbnail','first-buffer','first-turn','motion') {
        if ($test -eq 'motion') {
            $series = @(Import-Csv -LiteralPath "$folder/motion.csv")
        } else {
            $series = @($cold | Where-Object test -EQ $test)
            if (($series.run -join ',') -ne '1,2,3') { throw "Неполный ряд $build/$test" }
        }
        $failures = @($series | Where-Object result -NE 'ok').Count
        $times = [double[]]$series.total_ms
        if ($test -eq 'motion' -and !$failures -and ($times | Measure-Object -Sum).Sum -lt 10000) {
            throw "Вращение закончилось раньше 10 секунд $build"
        }
        [pscustomobject]@{
            build = $build
            test = $test
            cache = $series[0].cache
            attempts = $times.Count
            failed = $failures
            series_ms = if ($test -ne 'motion') { $series.total_ms -join ' / ' }
            median_ms = if (!$failures) { Get-Quantile $times 0.5 }
            p95_ms = if (!$failures -and $times.Count -ge 30) { Get-Quantile $times 0.95 }
        }
    }
}
if ($extra) {
    $extra | Export-Csv -LiteralPath "$root/$Stand-extra.csv" -NoTypeInformation
    $extra | Format-Table -AutoSize
}
if (($rows.failed + $rows.preflight_errors + $extra.failed) -gt 0) { throw 'Есть ошибки. См. сырые результаты.' }
