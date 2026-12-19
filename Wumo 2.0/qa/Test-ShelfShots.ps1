#requires -Version 7.4
# Проверяет уже сохранённые снимки самой программы. Не создаёт окон и не считывает экран.
param(
    [Parameter(Mandatory)][ValidatePattern('^preview(-[a-z0-9]+)*$')][string]$Package,
    [Parameter(Mandatory)][ValidatePattern('^[a-zA-Z0-9][a-zA-Z0-9_-]{0,36}$')][string]$RunPrefix
)
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path -LiteralPath "$PSScriptRoot/../artifacts/m1").Path
$hash = (Get-FileHash -LiteralPath "$root/$Package/Wumo.exe").Hash
Add-Type -AssemblyName System.Drawing
$sizes = [ordered]@{
    'settings' = @(1224,702)
    'showing' = @(1224,702)
    'open' = @(292,338)
    'pinned' = @(292,338)
    'strip' = @(26,116)
    'top-contrast' = @(662,168)
}
foreach ($percent in 100,125,150,175,200) {
    $dir = "$root/$RunPrefix-$percent"
    $ratio = $percent / 100
    $scale = $ratio.ToString([Globalization.CultureInfo]::InvariantCulture)
    if ((Get-Content -LiteralPath "$dir/result.txt" -Raw).Trim() -ne 'PASS' -or
        (Get-Content -LiteralPath "$dir/check.log" -Raw).Trim() -ne "PASS Shelf x$scale $hash") {
        throw "$percent% — неполная проверка или другая сборка"
    }
    $seen = @{}
    foreach ($name in $sizes.Keys) {
        $path = "$dir/$name.png"
        $png = (Get-FileHash -LiteralPath $path).Hash
        if ($seen.ContainsKey($png)) { throw "$percent% — совпали $name и $($seen[$png])" }
        $seen[$png]=$name
        $img = [System.Drawing.Bitmap]::new($path)
        try {
            $w,$h=$sizes[$name]
            if ([Math]::Abs($img.Width - $w*$ratio) -gt 1 -or [Math]::Abs($img.Height - $h*$ratio) -gt 1) {
                throw "$percent% — $name имеет размер $($img.Width) × $($img.Height)"
            }
            # В каждом состоянии присутствует цветной знак виджета или выбранного края.
            $found = $false
            for ($y=0; $y -lt $img.Height -and !$found; $y+=2) {
                for ($x=0; $x -lt $img.Width; $x+=2) {
                    $p=$img.GetPixel($x,$y)
                    if ($p.A -ge 200 -and $p.G -gt 150 -and $p.B -gt 165 -and $p.R -lt 100) {
                        $found=$true
                        break
                    }
                }
            }
            if (!$found) { throw "$percent% — отсутствует цветная отметка $name" }
        } finally { $img.Dispose() }
    }
    "PASS $percent% states=$($seen.Count)"
}
"PASS Shelf screenshots=30 EXE=$hash"
