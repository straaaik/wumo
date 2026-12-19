#requires -Version 7.4
param([Parameter(Mandatory)][string]$Fixtures)
$ErrorActionPreference = 'Stop'
$manifest = Get-Content -LiteralPath "$PSScriptRoot/fixtures.json" -Raw | ConvertFrom-Json
$samples = @('triangle.obj','triangle.ply','triangle.glb','triangle.gltf',
    'preview.3mf','preview.f3d','preview.f3z','preview.fcstd','preview.gcode','preview.sldprt','preview.sldasm')
foreach ($name in $samples) {
    $entry = @($manifest | Where-Object Path -EQ $name)
    if ($entry.Count -ne 1 -or (Get-FileHash -LiteralPath "$Fixtures/$name").Hash -ne $entry[0].Sha256) {
        throw "Нет эталона или отличается модель $name"
    }
}
