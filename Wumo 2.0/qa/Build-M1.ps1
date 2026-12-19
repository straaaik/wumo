#requires -Version 7.4
# Сборка экспериментального окна. Никакой установки или запуска интеграции.
param(
    [switch]$Offline, [switch]$Check,
    [ValidatePattern('^preview(-[a-z0-9]+)*$')][string]$Package = 'preview-parts'
)
. "$PSScriptRoot/Rust.ps1"
if ($Offline) { $env:CARGO_NET_OFFLINE = 'true' }
# Обычный cargo build из OPS-01 не должен заменить статический рендер при упаковке.
$env:CARGO_TARGET_DIR = "$base\target\static-render"
# Связать CRT с каждым конечным EXE. Не менять окружение сборки proc-macro.
cargo rustc --release --locked -p wumo-render --bin wumo-render -- -C target-feature=+crt-static
$env:CARGO_TARGET_DIR = "$base\target\slint-release"
$env:SLINT_EMBED_RESOURCES = 'true'
$manifest = 'probes/slint/Cargo.toml'
if ($Check) {
    & "$PSScriptRoot/Test-SampleSource.ps1" -Manifest $manifest
    cargo fmt --manifest-path $manifest -- --check
    cargo clippy --manifest-path $manifest --release --all-targets --locked -- -D warnings
    cargo test --manifest-path $manifest --release --locked
}
cargo rustc --manifest-path $manifest --release --locked --bin wumo-slint -- -C target-feature=+crt-static
$worker = 'target/static-render/release/wumo-render.exe'
$window = 'target/slint-release/release/wumo-slint.exe'
& "$PSScriptRoot/Test-M1Imports.ps1" -Binary $window,$worker
$dir = "$base\artifacts\m1\$Package"
New-Item -ItemType Directory -Force -Path "$dir\licenses" | Out-Null
Copy-Item -LiteralPath $worker -Destination $dir
Copy-Item -LiteralPath $window -Destination "$dir\Wumo.exe"
Copy-Item -LiteralPath '../design/3d-labs/fonts/Inter-OFL.txt','../design/3d-labs/fonts/JetBrainsMono-OFL.txt' -Destination "$dir\licenses"
Copy-Item -LiteralPath '../design/3d-labs/icons/LICENSE.txt' -Destination "$dir\licenses\Lucide.txt"
Get-ChildItem -LiteralPath $dir -File | Select-Object Name, Length
