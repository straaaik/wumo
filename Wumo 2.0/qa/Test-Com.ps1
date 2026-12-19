#requires -Version 7.4
# Локальная фабрика COM, синтетический поток в памяти, без регистрации в Windows.
param(
    [Parameter(Mandatory)][ValidatePattern('^[a-zA-Z0-9][a-zA-Z0-9_-]{0,40}$')][string]$Run,
    [ValidatePattern('^[a-z0-9][a-z0-9-]{0,28}$')][string]$Containers,
    [switch]$Offline,
    [switch]$Check
)
. "$PSScriptRoot/Rust.ps1"
$dir = "$base\artifacts\m1\$Run"
if (Test-Path -LiteralPath $dir) { throw 'Выберите новое имя прогона' }
if ($Offline) { $env:CARGO_NET_OFFLINE = 'true' }
$env:CARGO_TARGET_DIR = "$base\target"
cargo build --release --locked -p wumo-render
$env:CARGO_TARGET_DIR = "$base\target\com"
$manifest = 'probes/com/Cargo.toml'
if ($Check) {
    & "$PSScriptRoot/Test-SampleSource.ps1" -Manifest $manifest
    cargo fmt --manifest-path $manifest -- --check
    cargo clippy --manifest-path $manifest --all-targets --locked -- -D warnings
    cargo test --manifest-path $manifest --all-targets --locked
}
cargo build --manifest-path $manifest --locked
$client = "$env:CARGO_TARGET_DIR\debug\wumo-com-probe.exe"
$worker = "$env:CARGO_TARGET_DIR\debug\wumo-render.exe"
Copy-Item -LiteralPath 'target/release/wumo-render.exe' -Destination $worker
New-Item -ItemType Directory -Path $dir | Out-Null
$client, $worker | ForEach-Object { "$($_.Substring($base.Length+1)) $((Get-FileHash -LiteralPath $_).Hash)" } |
    Set-Content -LiteralPath "$dir/binaries.log"
$png = "$dir\thumbnail.png"
$fixtures = "$base/artifacts/rust-qa/m0b/models"
& "$PSScriptRoot/Test-ComFixtures.ps1" -Fixtures $fixtures
$extra = @()
if ($Containers) {
    $samples = "$base/artifacts/m1/$Containers"
    $manifest = Get-Content -LiteralPath "$samples/binaries.log"
    foreach ($name in 'assembly.3MF','missing-cover.3mf','broken-cover.3mf','tail.GCODE','alpha.fcstd') {
        $hash = (Get-FileHash -LiteralPath "$samples/$name").Hash
        if ($manifest -notcontains "$name $hash") { throw "Отличается тестовый файл $name" }
    }
    $extra += $samples
}
$lines = @(& $client $png $fixtures @extra | Tee-Object -FilePath "$dir/trace.log")
$lines
foreach ($fault in 'EarlyEnd','ExtraByte','InvalidCount') {
    if ($lines -notcontains "PASS length $fault read_fault=true bitmap=false retry=identical") {
        throw "Нет проверки размера IStream и повторного чтения после $fault"
    }
}
if (@($lines -match '^PASS queue timeout_ms=[0-9]+ stat=0 seek=0 read=0 bitmap=false retry_ms=[0-9]+ next=identical$').Count -ne 1) {
    throw 'Нет проверки очереди до чтения источника и восстановления после тайм-аута'
}
if ($Containers -and $lines -notcontains 'PASS COM 3mf=cover_and_mesh gcode=tail rgba_premultiplied=64,20,40,128') {
    throw 'Нет проверки полупрозрачного HBITMAP или выбора источника'
}
foreach ($name in 'obj','ply','glb','gltf') {
    if ($lines -notcontains "PASS COM $name bad_stream=false_bitmap triangle=identical") { throw "Нет проверки COM $name" }
}
foreach ($name in '3mf','f3d','f3z','fcstd','gcode','sldprt','sldasm') {
    if ($lines -notcontains "PASS COM $name bad_stream=false_bitmap preview=identical") { throw "Нет проверки COM $name" }
}
if ($lines -notcontains 'PASS STA and MTA identical') { throw 'Ошибка при сравнении STA и MTA' }
foreach ($fault in 'Empty','TooLarge','ReadError','Stat','Seek','Read') {
    if (!($lines -match "^PASS IStream $fault elapsed_ms=[0-9]+ bitmap_on_error=false retry=identical$")) {
        throw "Нет проверки восстановления IStream после $fault"
    }
}
# Эталон RGBA для текущего DEMO и View::default(), совпадает у Slint и GPUI.
if ($lines -notcontains 'FRAME 512x512 e9f42ca3a28ad5f7' -or $lines -notcontains 'PASS COM live=0 locks=0') {
    throw 'Некорректная миниатюра или неполный прогон COM'
}
Add-Type -AssemblyName System.Drawing
$img = [System.Drawing.Bitmap]::new($png)
try {
    if ($img.Width -ne 512 -or $img.Height -ne 512 -or $img.GetPixel(0,0).A -ne 0) {
        throw 'Ошибка при чтении PNG'
    }
} finally {
    $img.Dispose()
}
"PASS PNG 512x512 SHA256=$((Get-FileHash -LiteralPath $png).Hash)" | Tee-Object -FilePath "$dir/check.log"
