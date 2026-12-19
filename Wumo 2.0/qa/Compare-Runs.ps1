param(
    [Parameter(Mandatory)][ValidatePattern('^[a-z0-9][a-z0-9-]{0,20}$')][string]$First,
    [Parameter(Mandatory)][ValidatePattern('^[a-z0-9][a-z0-9-]{0,20}$')][string]$Second,
    [ValidatePattern('^[a-zA-Z0-9-]+$')][string]$Stand = 'win11-26300'
)
$ErrorActionPreference = 'Stop'
if ($First -eq $Second) { throw 'Нужны два независимых каталога.' }
$qa = Join-Path $PSScriptRoot '../artifacts/rust-qa'
function Get-Digest([string]$File) { (Get-FileHash -LiteralPath $File).Hash }
foreach ($name in 'git-source.csv','work-source.csv','package-output.csv','manifest.json','source.tar','f3d.csv') {
    $expected = Get-Digest "$qa/$First/$name"
    if ($expected -ne (Get-Digest "$qa/$Second/$name")) { throw "Различается $name" }
    "$name $expected"
}
$expectedF3d = Import-Csv -LiteralPath "$qa/$First/git-output.csv" | Where-Object path -Like 'f3d/*'
foreach ($name in 'stl-binary-color','stl-ascii','ring-165904') {
    $expected = Get-Digest "$qa/$First/git/$Stand/$name.png"
    foreach ($run in $First,$Second) {
        foreach ($kind in 'git','work','package') {
            if ($expected -ne (Get-Digest "$qa/$run/$kind/$Stand/$name.png")) { throw "Различается $run/$kind/$name" }
        }
    }
    "6/6 $name $expected"
}
foreach ($kind in 'git','work','package') {
    $old = Import-Csv -LiteralPath "$qa/$First/$kind-output.csv"
    $new = Import-Csv -LiteralPath "$qa/$Second/$kind-output.csv"
    $diff = @(Compare-Object $old $new -Property path,sha256 | Select-Object -ExpandProperty path -Unique)
    "Разные файлы в $kind ($($diff.Count) из $($old.Count)): $diff"
    foreach ($run in $First,$Second) {
        $inventory = Import-Csv -LiteralPath "$qa/$run/$kind-output.csv" | Where-Object path -Like 'f3d/*'
        if (Compare-Object $expectedF3d $inventory -Property path,sha256) { throw "F3D $run/$kind" }
        $log = Get-Content -LiteralPath "$qa/$run/$kind/$Stand/smoke.log"
        if ($log -match 'FAIL' -or "PASS $kind stl-truncated ReadError" -notin $log) { throw "STL $run/$kind" }
    }
}
"6/6 F3D ($($expectedF3d.Count) файлов), обрезанный STL отклонён"
