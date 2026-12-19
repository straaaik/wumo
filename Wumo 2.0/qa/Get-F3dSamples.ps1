$ErrorActionPreference = 'Stop'
$root = Join-Path $PSScriptRoot '../artifacts/rust-qa/f3d-data'
New-Item -ItemType Directory -Force -Path $root | Out-Null
# Git LFS, testing/data v4.0.1. Перед использованием сверяем OID оригинала.
$files = @{
    'cheese.stp' = 'ba8a36fcdb56c705c1165ef8ce8d1ff9ff292537fe9b71dee7a645fc7c4fc4b4'
    'cheese.igs' = 'd2368c0bc5cd557b3fce4419c3f76e8fb26b9cd94ffdbb6964bba329ce1193ec'
    'phong_cube.fbx' = '49bb59603b077c726ced3c3250b8ea88caf447442ec4c371288987ab3dc4a0ca'
}
Invoke-WebRequest -Uri 'https://raw.githubusercontent.com/f3d-app/f3d/v4.0.1/testing/data/DATA_LICENSES.md' -OutFile "$root/DATA_LICENSES.md"
foreach ($name in $files.Keys) {
    $file = "$root/$name"
    if (!(Test-Path -LiteralPath $file) -or (Get-FileHash -LiteralPath $file).Hash -ne $files[$name]) {
        Invoke-WebRequest -Uri "https://media.githubusercontent.com/media/f3d-app/f3d/v4.0.1/testing/data/$name" -OutFile $file
    }
    if ((Get-FileHash -LiteralPath $file).Hash -ne $files[$name]) { throw "Неверная сумма $name" }
    "$name OK"
}
