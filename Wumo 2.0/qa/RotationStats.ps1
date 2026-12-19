#requires -Version 7.4
# Сводка только завершённого прогона Measure-ThumbnailJobs.ps1 -Rotation.
param([Parameter(Mandatory)][ValidatePattern('^[a-z0-9][a-z0-9-]{0,28}$')][string]$Run)
$ErrorActionPreference = 'Stop'
$root="$PSScriptRoot/../artifacts/m1/$Run"
$rows = @(Import-Csv -LiteralPath "$root/rotation.csv")
if (!$rows.Count -or @($rows | Where-Object {
    $_.model -notin '165904','1394400' -or $_.status -ne 'ok' -or [long]$_.repeat_bytes -ne 0 -or
    ($_.phase -ne 'open' -and ([long]$_.read_us -or [long]$_.parse_us))
}).Count) { throw 'Ошибки при вращении или повторная передача модели' }
$metrics = 'total_us','interval_us','setup_us','send_us','receive_us','confirm_us','read_us','parse_us','draw_us','cpu_us','private_bytes','working_bytes','peak_job_bytes'
$stats = foreach ($model in '165904','1394400') {
    $part = @($rows | Where-Object model -EQ $model)
    $sessions = @($part | Group-Object -Property run)
    if ($sessions.Count -ne 34) { throw "Неполный набор сессий $model" }
    foreach ($s in $sessions) {
        $phases = $s.Group.phase -join ','
        if ([int]$s.Name -notin (-2..31) -or
            ($s.Name -ne '31' -and $phases -ne 'open,turn,return') -or
            ($s.Name -eq '31' -and $phases -notmatch '^open,warm,warm,(motion,){30,}return$')) {
            throw "Неверная последовательность для $model в сессии $($s.Name)"
        }
    }
    foreach ($phase in 'open','turn','return','motion') {
        $data = @($part | Where-Object {
            $_.phase -eq $phase -and [int]$_.run -gt 0 -and ($phase -eq 'motion' -or [int]$_.run -le 30)
        })
        if ($data.Count -lt 30) { throw "Мало повторов $model $phase" }
        if ($phase -eq 'motion') {
            $duration = ($data | Measure-Object -Property interval_us -Sum).Sum
            if ($duration -lt 9999000) { throw 'Интервал движения меньше 10 с с учётом округления' }
        }
        foreach ($metric in $metrics) {
            $values = @($data | ForEach-Object {[long]$_.$metric})
            $sorted = @($values | Sort-Object)
            $n = $sorted.Count
            $middle = [int][Math]::Floor($n/2)
            [pscustomobject]@{
                model=$model
                phase=$phase
                metric=$metric
                count=$n
                median=(($sorted[$middle]+$sorted[$n-1-$middle])/2).ToString([Globalization.CultureInfo]::InvariantCulture)
                p95=$sorted[[int][Math]::Ceiling(0.95*$n)-1]
                min=$sorted[0]
                max=$sorted[-1]
                first=$values[0]
                last=$values[-1]
                sum=($values | Measure-Object -Sum).Sum
            }
        }
    }
}
$stats | Export-Csv -LiteralPath "$root/stats.csv" -NoTypeInformation -NoClobber
$stats | Where-Object metric -in 'total_us','private_bytes' | Format-Table model,phase,metric,count,median,p95
"PASS rotation sessions=68 frames=$($rows.Count) errors=0"
