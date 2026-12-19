#requires -Version 7.4
# Одинаковая геометрия в JSON с data URI и в контейнере GLB с блоком BIN.
param([Parameter(Mandatory)][string]$OutputDir)
$ErrorActionPreference = 'Stop'
Copy-Item -LiteralPath "$PSScriptRoot/models/assembly.gltf" -Destination $OutputDir
$doc = Get-Content -LiteralPath "$OutputDir/assembly.gltf" -Raw | ConvertFrom-Json -AsHashtable
$data = [Convert]::FromBase64String($doc.buffers[0].uri.Split(',')[1])
$doc.buffers[0].Remove('uri')
if ($data.Length -ne $doc.buffers[0].byteLength -or $data.Length % 4) { throw 'Неверный буфер сборки' }
$json = $doc | ConvertTo-Json -Depth 20 -Compress
$json = [Text.Encoding]::UTF8.GetBytes($json.PadRight($json.Length + (4 - $json.Length % 4) % 4))
$writer = [IO.BinaryWriter]::new([IO.File]::Open("$OutputDir/assembly.glb", [IO.FileMode]::CreateNew))
try {
    $writer.Write([uint32]0x46546c67)
    $writer.Write([uint32]2)
    $writer.Write([uint32](28 + $json.Length + $data.Length))
    $writer.Write([uint32]$json.Length)
    $writer.Write([uint32]0x4e4f534a)
    $writer.Write($json)
    $writer.Write([uint32]$data.Length)
    $writer.Write([uint32]0x004e4942)
    $writer.Write($data)
} finally { $writer.Dispose() }
