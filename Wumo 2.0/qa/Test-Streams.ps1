#requires -Version 7.4
# Воспроизводимая проверка без окон. Из M0 читаем только готовые файлы.
param(
    [Parameter(Mandatory)][ValidatePattern('^[a-z0-9][a-z0-9-]{0,28}$')][string]$Run,
    [ValidatePattern('^preview(-[a-z0-9]+)*$')][string]$Package = 'preview-parts',
    [switch]$LegacyMesh,
    [ValidatePattern('^preview(-[a-z0-9]+)*$')][string]$PreviousPackage,
    [switch]$Offline
)
. "$PSScriptRoot/Environment.ps1"
. "$PSScriptRoot/Rust.ps1"
if ($Offline) { $env:CARGO_NET_OFFLINE = 'true' }
$dir = "$base/artifacts/m1/$Run"
if (Test-Path -LiteralPath $dir) { throw 'Выберите новое имя прогона' }
$inputRoot = "$qa/m0b"
$fixtures = "$inputRoot/models"
$compare = "$inputRoot/probe/bin/Release/net10.0-windows/PixelThumbs.WorkerChecks.exe"
$reference = "$inputRoot/git/win11-26300"
$worker = "$base/artifacts/m1/$Package/wumo-render.exe"
$manifest = Get-Content -LiteralPath "$PSScriptRoot/fixtures.json" -Raw | ConvertFrom-Json
foreach ($item in $manifest | Where-Object { $_.Format -in '.stl','.obj','.ply','.glb','.gltf' }) {
    if ((Get-Fingerprint "$fixtures/$($item.Path)") -ne $item.Sha256) {
        throw "Отличается модель $($item.Id)"
    }
}
New-Item -ItemType Directory -Path $dir | Out-Null
cargo build --release --locked -p wumo-render
foreach ($file in $compare,$worker,"$base/target/release/wumo-render.exe","$base/artifacts/m1/$Package/Wumo.exe") {
    "$($file.Substring($base.Length+1)) $(Get-Fingerprint $file)" | Add-Content -LiteralPath "$dir/binaries.log"
}
# Свежий каталог отдельно от m0b/rust. Сравниваем рендер именно из пакета.
$lines = @(& $compare rust $worker $fixtures $reference $dir | Tee-Object -FilePath "$dir/compare.log")
$lines
if (@($lines -match 'различаются 0 из 262144 пикселей').Count -ne 4) {
    throw 'Число совпавших эталонных кадров отличается от четырёх'
}
# Клиент использует тот же бинарник, что и редактор. Предельный тест ниже берёт target/release.
if (!$LegacyMesh) {
    & "$PSScriptRoot/New-Scene.ps1" -OutputDir $dir
    foreach ($ext in 'gltf','glb') {
        "assembly.$ext $(Get-Fingerprint "$dir/assembly.$ext")" | Add-Content -LiteralPath "$dir/binaries.log"
    }
}
$extra = @()
if ($PreviousPackage) {
    $previous = "$base/artifacts/m1/$PreviousPackage/wumo-render.exe"
    if ((Get-Fingerprint $previous) -eq (Get-Fingerprint $worker)) { throw 'Для сверки нужны разные сборки рендера' }
    "$($previous.Substring($base.Length+1)) $(Get-Fingerprint $previous)" | Add-Content -LiteralPath "$dir/binaries.log"
    $extra += $previous
}
cargo run --locked --release -p wumo-preview --example check -- $fixtures "$dir/export.png" $worker "$PSScriptRoot/models" @extra |
    Tee-Object -FilePath "$dir/preview.log"
if ($PreviousPackage) {
    $views = @(Get-Content -LiteralPath "$dir/preview.log" | Where-Object { $_ -match '^PASS .* equal_frames=24$' })
    if ($views.Count -ne 4 -or $views -notcontains 'PASS "cancel.stl" equal_frames=24') {
        throw 'Нет полного сравнения четырёх моделей с предыдущей сборкой'
    }
}
if ((Get-Fingerprint "$dir/export.obj.png") -ne (Get-Fingerprint "$dir/export.ply.png")) {
    throw 'PNG одной модели в OBJ и PLY различаются'
}
foreach ($name in 'export.png','export.obj.png','export.ply.png') {
    $image = [System.Drawing.Bitmap]::new("$dir/$name")
    try {
        if ($image.Width -ne 512 -or $image.Height -ne 512 -or $image.GetPixel(0,0).A -ne 0) {
            throw "Неверный размер или прозрачность $name"
        }
        "PASS $name 512x512 transparent-corner" | Tee-Object -FilePath "$dir/preview.log" -Append
    } finally { $image.Dispose() }
}
# Для сравнения загружаем локальную сборку M0 только в изолированном приложении .NET.
$baseline = Split-Path -LiteralPath $compare
$core = Get-Fingerprint "$baseline/PixelThumbs.Core.dll"
if ($core -ne '3221C078F88238A55C29903FF30A987BE75201F5142D6F792502D56A0F3751D4') {
    throw 'Изменилась сборка PixelThumbs.Core.dll. Проверьте происхождение эталона M0.'
}
New-Item -ItemType Directory -Path "$dir/probe" | Out-Null
Copy-Item -LiteralPath "$inputRoot/git/Directory.Build.props","$inputRoot/git/NuGet.Config","$PSScriptRoot/Probe/Probe.csproj","$PSScriptRoot/MeshProbe/Program.cs" -Destination "$dir/probe"
foreach ($suffix in 'obj','ply') {
    $name = "bracket.$suffix"
    Copy-Item -LiteralPath "$PSScriptRoot/models/$name" -Destination "$dir/probe"
    "$name $(Get-Fingerprint "$dir/probe/$name")" | Add-Content -LiteralPath "$dir/binaries.log"
}
"PixelThumbs.Core.dll $core" | Add-Content -LiteralPath "$dir/binaries.log"
dotnet build "$dir/probe/Probe.csproj" --configfile "$dir/probe/NuGet.Config" "-p:Baseline=$baseline" -m:1 --disable-build-servers -c Release
$probe = "$dir/probe/bin/Release/net10.0-windows/PixelThumbs.WorkerChecks.dll"
$mesh = @(dotnet $probe $fixtures $dir | Tee-Object -FilePath "$dir/mesh.log")
$mesh
$expected = if ($LegacyMesh) {6} else {12}
if (@($mesh -match 'alpha_diff=0 rgb_diff=0$').Count -ne $expected) { throw 'Неполное сравнение с 1.1.0' }
$large = @(cargo test --locked --release -p wumo-preview largest_binary_stream_and_second_view -- --ignored --nocapture |
    Tee-Object -FilePath "$dir/large.log")
$large
if (!($large -match '^PASS large bytes=536870884 count=10737416 .* identical=2$')) {
    throw 'Нет результата для предельного STL'
}
