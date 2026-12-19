#requires -Version 7.4
# Только синтетика. Ни один файл не открывается в Проводнике или окне Wumo.
param(
    [Parameter(Mandatory)][ValidatePattern('^[a-z0-9][a-z0-9-]{0,28}$')][string]$Run,
    [ValidatePattern('^preview(-[a-z0-9]+)*$')][string]$Package = 'preview-parts',
    [switch]$Offline
)
. "$PSScriptRoot/Environment.ps1"
. "$PSScriptRoot/Rust.ps1"
if ($Offline) { $env:CARGO_NET_OFFLINE='true' }
$dir = "$base/artifacts/m1/$Run"
if (Test-Path -LiteralPath $dir) { throw 'Выберите новое имя прогона' }
$worker = "$base/artifacts/m1/$Package/wumo-render.exe"
$inputRoot = "$qa/m0b"
$fixtures = "$inputRoot/models"
$manifest = Get-Content -LiteralPath "$PSScriptRoot/fixtures.json" -Raw | ConvertFrom-Json
foreach ($ext in 'stl','obj','ply','glb','gltf','3mf','fcstd','f3d','f3z','sldprt','sldasm','gcode') {
    $stems = if ($ext -eq 'stl') { 'triangle','truncated' } elseif ($ext -in 'obj','ply','glb','gltf') { 'triangle','invalid' } else { 'preview','invalid' }
    foreach ($stem in $stems) {
        $item = @($manifest | Where-Object Path -EQ "$stem.$ext")
        if ($item.Count -ne 1 -or (Get-Fingerprint "$fixtures/$stem.$ext") -ne $item[0].Sha256) {
            throw "Отличается файл $stem.$ext"
        }
    }
}
New-Item -ItemType Directory -Path "$dir/probe" | Out-Null
function New-TestArchive([string]$Name,[System.Collections.IDictionary]$Parts) {
    $stream = [IO.File]::Open("$dir/$Name",[IO.FileMode]::CreateNew)
    try {
        $zip = [IO.Compression.ZipArchive]::new($stream,[IO.Compression.ZipArchiveMode]::Create)
        try {
            foreach ($part in $Parts.GetEnumerator()) {
                $entry = $zip.CreateEntry($part.Key)
                $entry.LastWriteTime = [DateTimeOffset]::new(2026,1,1,0,0,0,[TimeSpan]::Zero)
                $body = $entry.Open()
                try {
                    if ($part.Value -is [string]) { $bytes = [Text.Encoding]::UTF8.GetBytes($part.Value) }
                    else { $bytes = [byte[]]$part.Value }
                    $body.Write($bytes,0,$bytes.Length)
                } finally { $body.Dispose() }
            }
        } finally { $zip.Dispose() }
    } finally { $stream.Dispose() }
}
$gcode = [IO.File]::ReadAllLines("$fixtures/preview.gcode")
$cover = [Convert]::FromBase64String($gcode[1].Substring(2))
$parts = [ordered]@{
    '_rels/.rels' = @'
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rel1" Type="http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel" Target="/3D/Main%20Part.model"/>
<Relationship Id="rel2" Type="http://schemas.openxmlformats.org/package/2006/relationships/metadata/thumbnail" Target="/Metadata/cover.png"/>
</Relationships>
'@
    '3D/Main Part.model' = @'
<model unit="millimeter" xmlns="http://schemas.microsoft.com/3dmanufacturing/core/2015/02" xmlns:p="http://schemas.microsoft.com/3dmanufacturing/production/2015/06">
<resources><object id="1" type="model"><components>
<component objectid="7" p:path="sub/part.model" transform="1 0 0 0 1 0 0 0 1 3 2 0"/>
</components></object></resources>
<build><item objectid="1"/><item objectid="1" transform="0 1 0 -1 0 0 0 0 1 35 5 2"/></build></model>
'@
    '3D/sub/part.model' = @'
<model unit="centimeter" xmlns="http://schemas.microsoft.com/3dmanufacturing/core/2015/02">
<resources>
<basematerials id="1"><base name="A" displaycolor="#FFAA33"/><base name="B" displaycolor="#3344CC"/></basematerials>
<object id="7" type="model" pid="1" pindex="0"><mesh><vertices>
<vertex x="0" y="0" z="0"/><vertex x="1" y="0" z="0"/>
<vertex x="0" y="1" z="0"/><vertex x="0" y="0" z="1"/>
</vertices><triangles>
<triangle v1="0" v2="2" v3="1"/><triangle v1="0" v2="1" v3="3" p1="1"/>
<triangle v1="1" v2="2" v3="3"/><triangle v1="2" v2="0" v3="3" p1="1"/>
</triangles></mesh></object></resources><build/></model>
'@
    'Metadata/cover.png' = $cover
}
New-TestArchive 'assembly.3MF' $parts
$parts['Metadata/cover.png'] = 'broken'
New-TestArchive 'broken-cover.3mf' $parts
$parts.Remove('Metadata/cover.png')
New-TestArchive 'missing-cover.3mf' $parts
$parts['Metadata/cover.png'] = $cover
$parts['3D/sub/part.model'] = '<model'
New-TestArchive 'broken-mesh.3mf' $parts
$parts.Remove('3D/sub/part.model')
New-TestArchive 'missing-mesh.3mf' $parts
New-TestArchive 'empty.fcstd' @{ 'Document.xml' = '<Document/>' }
$tail = [IO.File]::Open("$dir/tail.GCODE",[IO.FileMode]::CreateNew)
try {
    $tail.Position = 3MB
    $tail.WriteByte(10)
    $payload = [IO.File]::ReadAllBytes("$fixtures/preview.gcode")
    $tail.Write($payload,0,$payload.Length)
} finally { $tail.Dispose() }

Add-Type -AssemblyName System.Drawing
function New-TestRaster([Drawing.Color]$Color,[Drawing.Imaging.ImageFormat]$Encoding) {
    $image = [Drawing.Bitmap]::new(8,8)
    $buffer = [IO.MemoryStream]::new()
    try {
        for ($i=0; $i -lt 8; ++$i) {
            for ($j=0; $j -lt 8; ++$j) { $image.SetPixel($i,$j,$Color) }
        }
        $image.Save($buffer,$Encoding)
        return ,$buffer.ToArray()
    } finally { $image.Dispose(); $buffer.Dispose() }
}
$jpg = [Convert]::ToBase64String((New-TestRaster ([Drawing.Color]::Red) ([Drawing.Imaging.ImageFormat]::Jpeg)))
@("; thumbnail_JPG begin 8x8 $($jpg.Length)", "; $jpg", "; thumbnail_JPG end") |
    Set-Content -LiteralPath "$dir/jpeg.gcode" -Encoding ascii
$alpha = New-TestRaster ([Drawing.Color]::FromArgb(128,128,40,80)) ([Drawing.Imaging.ImageFormat]::Png)
New-TestArchive 'alpha.fcstd' @{ 'Thumbnails/thumbnail.png' = $alpha }
"wumo-render.exe $(Get-Fingerprint $worker)" | Set-Content -LiteralPath "$dir/binaries.log"
# Проверяем только заявленную длину входа, не создавая модели размером до 512 МиБ.
$headers = @(cargo run --locked --release -p wumo-preview --example input_limits -- $worker |
    Tee-Object -FilePath "$dir/limits.log")
$headers
if ($headers -notcontains 'PASS T06 header_checks=102 model_bytes_sent=0') { throw 'Неполная проверка длины входа' }
$geometry = @(cargo run --locked --release -p wumo-preview --example mesh_limits -- $worker |
    Tee-Object -FilePath "$dir/geometry.log")
$geometry
if ($geometry -notcontains 'PASS T06 mesh_inputs=16 visible=12 rejected=4 matching_pairs=6') { throw 'Неполная проверка геометрии' }
Get-ChildItem -LiteralPath $dir -File | Where-Object Extension -NE '.log' | ForEach-Object {
    "$($_.Name) $(Get-Fingerprint $_.FullName)" | Add-Content -LiteralPath "$dir/binaries.log"
}
$lines = @(cargo run --locked --release -p wumo-preview --example containers -- $worker $fixtures $dir |
    Tee-Object -FilePath "$dir/preview.log")
$lines
if (@($lines -match '^PASS ').Count -ne 12) { throw 'Неполная проверка встроенных миниатюр' }
$baseline = "$inputRoot/probe/bin/Release/net10.0-windows"
$core = Get-Fingerprint "$baseline/PixelThumbs.Core.dll"
if ($core -ne '3221C078F88238A55C29903FF30A987BE75201F5142D6F792502D56A0F3751D4') { throw 'Изменился эталон M0' }
"PixelThumbs.Core.dll $core" | Add-Content -LiteralPath "$dir/binaries.log"
Copy-Item -LiteralPath "$inputRoot/git/Directory.Build.props","$inputRoot/git/NuGet.Config","$PSScriptRoot/Probe/Probe.csproj","$PSScriptRoot/MeshProbe/Program.cs" -Destination "$dir/probe"
dotnet build "$dir/probe/Probe.csproj" --configfile "$dir/probe/NuGet.Config" "-p:Baseline=$baseline" -m:1 --disable-build-servers -c Release
$probe = "$dir/probe/bin/Release/net10.0-windows/PixelThumbs.WorkerChecks.dll"
$mesh = @(dotnet $probe --3mf $dir | Tee-Object -FilePath "$dir/mesh.log")
$mesh
if (@($mesh -match 'alpha_diff=0 rgb_diff=0$').Count -ne 2) { throw 'Неполное сравнение с 1.1.0' }
