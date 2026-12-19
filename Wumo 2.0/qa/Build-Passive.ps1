#requires -Version 7.4
# Только тестовые EXE. Не перезаписывает папку работающего редактора.
param([switch]$Offline, [switch]$Check)
. "$PSScriptRoot/Rust.ps1"
if ($Offline) { $env:CARGO_NET_OFFLINE = 'true' }
$env:CARGO_TARGET_DIR = "$base\target"
cargo build --release --locked -p wumo-render
cargo build --release --locked -p wumo-win --example focus_source
$env:CARGO_TARGET_DIR = "$base\target\slint-release"
$env:SLINT_EMBED_RESOURCES = 'true'
$manifest = 'probes/slint/Cargo.toml'
if ($Check) {
    cargo fmt --manifest-path $manifest -- --check
    cargo clippy --manifest-path $manifest --release --locked --all-targets -- -D warnings
}
cargo build --manifest-path $manifest --example passive_slint --locked --release
Copy-Item -LiteralPath 'target/release/wumo-render.exe' -Destination 'target/slint-release/release/examples'
Get-Item -LiteralPath 'target/slint-release/release/examples/passive_slint.exe' | Select-Object Name, Length
& "$PSScriptRoot/Build-Gpui.ps1" -Offline:$Offline -Check:$Check -Passive
