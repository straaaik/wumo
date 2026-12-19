#requires -Version 7.4
# Для изолированного прогона на интерактивном рабочем столе Windows.
# В течение проверки передний план должен оставаться у тестового источника.
param(
    [Parameter(Mandatory)][ValidatePattern('^[a-zA-Z0-9][a-zA-Z0-9_-]{0,40}$')][string]$Run,
    [ValidateRange(1,10)][int]$Repeat = 1,
    [switch]$Edge
)
. "$PSScriptRoot/Rust.ps1"
$dir = "$base\artifacts\m1\$Run"
if (Test-Path -LiteralPath $dir) { throw 'Выберите новое имя прогона' }
$source = "$base\target\release\examples\focus_source.exe"
$slint = "$base\target\slint-release\release\examples\passive_slint.exe"
$gpui = "$base\target\gpui\debug\examples\passive_gpui.exe"
$workers = @($slint,$gpui) | ForEach-Object {Join-Path (Split-Path -LiteralPath $_) 'wumo-render.exe'}
$files = @($source, $slint, $gpui) + $workers
foreach ($file in $files) {
    if (!(Test-Path -LiteralPath $file -PathType Leaf)) { throw "Сначала выполните Build-Passive.ps1. Отсутствует $(Split-Path -Leaf $file)" }
}
New-Item -ItemType Directory -Path $dir | Out-Null
$files | ForEach-Object { "$($_.Substring($base.Length+1)) $((Get-FileHash -LiteralPath $_).Hash)" } |
    Set-Content -LiteralPath "$dir/binaries.log"
$previous=$env:WUMO_EDGE_PROBE
try {
    $env:WUMO_EDGE_PROBE = if ($Edge) { $dir } else { $null }
    $process = Start-Process -FilePath $source -ArgumentList "$Repeat" -WorkingDirectory $base -WindowStyle Hidden -PassThru -RedirectStandardOutput "$dir/trace.log" -RedirectStandardError "$dir/errors.log"
} finally {
    $env:WUMO_EDGE_PROBE=$previous
}
if (!$process.WaitForExit(50000 + 52000 * $Repeat)) { throw "Тайм-аут источника, PID $($process.Id)" }
$log = @(Get-Content -LiteralPath "$dir/trace.log" -Encoding UTF8)
$log
if ($process.ExitCode -ne 0) {
    Get-Content -LiteralPath "$dir/errors.log" -Encoding UTF8 -Tail 4
    throw "Сценарий прерван. См. логи $Run."
}
foreach ($candidate in 'Slint','GPUI') {
    if (@($log | Where-Object { $_ -eq "PASS $candidate" }).Count -ne $Repeat) {
        throw "Нет полного прогона $candidate"
    }
}
if ($Edge) {
    $images=@(Get-ChildItem -LiteralPath $dir -Filter '*.png')
    if ($images.Count -ne 8 * $Repeat) { throw 'Нет полного набора состояний панели' }
    foreach ($image in $images) {
        $bitmap=[System.Drawing.Bitmap]::new($image.FullName)
        try {
            $vertical = $image.Name -match 'Left|Right'
            if (($bitmap.Height -gt $bitmap.Width) -ne $vertical) { throw "Неверная ориентация $($image.Name)" }
        } finally { $bitmap.Dispose() }
    }
    "PASS Edge Slint + GPUI x$Repeat" | Tee-Object -FilePath "$dir/check.log"
    return
}
$frames = @($log | Where-Object { $_ -match '^FRAME 512x512 [0-9a-f]{16}$' })
if ($frames.Count -ne 2 * $Repeat -or @($frames | Sort-Object -Unique).Count -ne 1) { throw 'Не совпадают исходные кадры' }
"PASS Slint + GPUI x$Repeat", $frames[0] | Tee-Object -FilePath "$dir/check.log"
