#requires -Version 7.4
# Никаких снимков рабочего стола и системного ввода. Пробы закрываются сами.
param(
    [Parameter(Mandatory)][ValidatePattern('^[a-zA-Z0-9][a-zA-Z0-9_-]{0,40}$')][string]$Run,
    [ValidateSet('1','1.25','1.5','1.75','2')][string]$Scale = '1',
    [switch]$Gpui,
    [switch]$Shelf,
    [ValidatePattern('^preview(-[a-z0-9]+)*$')][string]$Package = 'preview-parts'
)
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path -LiteralPath "$PSScriptRoot/..").Path
$dir = "$root\artifacts\m1\$Run"
if (Test-Path -LiteralPath $dir) { throw 'Выберите новое имя прогона' }
$exe = if ($Gpui) { "$root\target\gpui\debug\wumo-gpui.exe" } else { "$root\artifacts\m1\$Package\Wumo.exe" }
$worker = Join-Path (Split-Path -LiteralPath $exe) 'wumo-render.exe'
$old = @(Get-Process -Name wumo-render -ErrorAction SilentlyContinue | Select-Object -ExpandProperty Id)
if ($Gpui) {
    if ($Scale -ne '1') { throw 'Масштаб GPUI задаёт монитор Windows' }
    New-Item -ItemType Directory -Path $dir | Out-Null
    $argsM1 = @('--qa')
} else {
    $env:SLINT_SCALE_FACTOR = $Scale
    $mode=if ($Shelf) {'--qa-edge'} else {'--qa'}
    $argsM1 = @($mode,"artifacts/m1/$Run")
}
# У запущенного окна и всех его потомков не должно быть доступа к DLL через
# PATH среды сборки. GPUI пока остаётся отдельной пробой для разработчиков.
$previousPath = $env:PATH
try {
    if (!$Gpui) { $env:PATH = "$env:SystemRoot\System32;$env:SystemRoot" }
    $process = Start-Process -FilePath $exe -WorkingDirectory $root -ArgumentList $argsM1 -WindowStyle Hidden -PassThru -RedirectStandardError "$dir.err.log" -RedirectStandardOutput "$dir.out.log"
} finally {
    $env:PATH = $previousPath
}
if (!$process.WaitForExit(97000)) { throw "Тайм-аут окна, PID $($process.Id)" }
if ($process.ExitCode -ne 0) { throw "Сбой программы, см. $Run.err.log" }
Start-Sleep -Milliseconds 500
$new = @(Get-Process -Name wumo-render -ErrorAction SilentlyContinue | Where-Object { $_.Id -notin $old -and $_.Path -eq $worker })
if ($new.Count) { throw 'После выхода остался процесс рендера' }
$hash = (Get-FileHash -LiteralPath $exe).Hash
if ($Gpui) {
    $result = Get-Content -LiteralPath "$dir.out.log" -Raw
    if ($result -notmatch 'PASS sample' -or $result -match 'FAIL') { throw "Сценарий GPUI не пройден. $result" }
    "PASS GPUI $hash" | Tee-Object -FilePath "$dir/check.log"
    return
}
$result = Get-Content -LiteralPath "$dir\result.txt" -Raw
if ($Shelf) {
    if ($result -ne 'PASS') { throw $result }
    "PASS Shelf x$Scale $hash" | Tee-Object -FilePath "$dir/check.log"
    return
}
if ($result -ne 'PASS') { throw $result }
Add-Type -AssemblyName System.Drawing
$ratio = [double]::Parse($Scale,[Globalization.CultureInfo]::InvariantCulture)
foreach ($layout in 'widgets','A','B','C') {
    $states = @('start','style','narrow','orbit','off','key','empty','general','search','error','contrast')
    if ($layout -eq 'widgets') {
        $states = @('start','style','formats','search','return','off','key','clipboard','empty','general','narrow','narrow-controls','narrow-formats','narrow-clipboard','contrast','error')
    }
    if ($layout -eq 'A') { $states += 'wide' }
    foreach ($state in $states) {
        $bitmap = [System.Drawing.Bitmap]::new("$dir\$layout-$state.png")
        try {
            $width, $height = switch ($state) {
                'wide' { (1342 * $ratio),(802 * $ratio) }
                { $_ -in 'narrow','narrow-controls','narrow-formats','narrow-clipboard','orbit' } { (606 * $ratio),(416 * $ratio) }
                default {
                    if ($layout -eq 'widgets') { (1224 * $ratio),(702 * $ratio) }
                    elseif ($layout -eq 'B') { (752 * $ratio),(492 * $ratio) }
                    else { (1040 * $ratio),(702 * $ratio) }
                }
            }
            if ([Math]::Abs($bitmap.Width - $width) -gt 1 -or [Math]::Abs($bitmap.Height - $height) -gt 1) {
                throw "$layout-$state размер $($bitmap.Width) × $($bitmap.Height)"
            }
            if ($layout -eq 'C' -and $state -eq 'search') {
                # В зазоре между меню и разделом не должно быть пикселей модели.
                for ($y=500; $y -lt 646; $y++) {
                    $pixel = $bitmap.GetPixel([int](202 * $ratio), [int]($y * $ratio))
                    if ($pixel.GetBrightness() -gt 0.2) { throw 'Миниатюра вышла за границы меню C' }
                }
            }
        } finally { $bitmap.Dispose() }
    }
}
"PASS Slint widgets + A/B/C x$Scale $hash","PATH System32 + Windows","RGBA verified in memory","Worker $((Get-FileHash -LiteralPath $worker).Hash)" | Tee-Object -FilePath "$dir\check.log"
