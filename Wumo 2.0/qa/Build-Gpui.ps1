#requires -Version 7.4
param([switch]$Offline, [switch]$Check, [switch]$Passive)
. "$PSScriptRoot/Rust.ps1"
if ($Offline) { $env:CARGO_NET_OFFLINE = 'true' }
$env:CARGO_TARGET_DIR = "$base\target"
cargo build --release --locked -p wumo-render
$kit = "$tools\cpp\c\Include\10.0.26100.0"
$bin = "$tools\cpp\c\bin\10.0.26100.0\x64"
if (Test-Path -LiteralPath "$bin\fxc.exe") {
    $env:GPUI_FXC_PATH = "$bin\fxc.exe"
    $env:INCLUDE = "$tools\vc\include;$kit\um;$kit\shared;$kit\ucrt;$kit\winrt"
    $env:PATH = "$bin;$env:PATH"
}
$env:CARGO_TARGET_DIR = "$base\target\gpui"
$manifest = 'probes/gpui/Cargo.toml'
if ($Check) {
    & "$PSScriptRoot/Test-SampleSource.ps1" -Manifest $manifest
    cargo fmt --manifest-path $manifest -- --check
    cargo clippy --manifest-path $manifest --locked --all-targets -- -D warnings
    cargo test --manifest-path $manifest --locked
}
if ($Passive) {
    cargo build --manifest-path $manifest --example passive_gpui --locked
    Copy-Item -LiteralPath 'target/release/wumo-render.exe' -Destination 'target/gpui/debug/examples'
    Get-Item -LiteralPath 'target/gpui/debug/examples/passive_gpui.exe' | Select-Object Name, Length
    return
}
cargo build --manifest-path $manifest --locked
Copy-Item -LiteralPath 'target/release/wumo-render.exe' -Destination 'target/gpui/debug'
Get-Item -LiteralPath 'target/gpui/debug/wumo-gpui.exe' | Select-Object Name, Length
