#requires -Version 7.4
# Только тестовый процесс, прямой вызов экспортов. Нет регистрации и системной активации классов.
param(
    [Parameter(Mandatory)][ValidatePattern('^[a-z0-9][a-z0-9-]{0,28}$')][string]$Run,
    [ValidatePattern('^preview(-[a-z0-9]+)*$')][string]$Package = 'preview-parts',
    [switch]$Offline
)
. "$PSScriptRoot/Rust.ps1"
if ($Offline) { $env:CARGO_NET_OFFLINE='true' }
$dir = "$base/artifacts/m1/$Run"
if (Test-Path -LiteralPath $dir) { throw 'Выберите новое имя прогона' }
$env:CARGO_TARGET_DIR = "$base/target/com"
$manifest = 'probes/com/Cargo.toml'
& "$PSScriptRoot/Test-SampleSource.ps1" -Manifest $manifest
cargo fmt --manifest-path $manifest -- --check
cargo clippy --manifest-path $manifest --locked --all-targets -- -D warnings
cargo test --manifest-path $manifest --locked --all-targets
cargo rustc --manifest-path $manifest --lib --locked --release -- -C target-feature=+crt-static
cargo rustc --manifest-path $manifest --bin wumo-com-probe --locked --release -- -C target-feature=+crt-static
$lib = "$env:CARGO_TARGET_DIR/release/wumo_thumbnail_probe.dll"
$hostFile = "$env:CARGO_TARGET_DIR/release/wumo-com-probe.exe"
$worker = "$base/artifacts/m1/$Package/wumo-render.exe"
& "$PSScriptRoot/Test-M1Imports.ps1" -Binary $lib,$hostFile,$worker
$exports = & dumpbin.exe /nologo /exports $lib
if (!($exports -match '\sDllGetClassObject$') -or !($exports -match '\sDllCanUnloadNow$') -or ($exports -match 'Dll(Unr|R)egisterServer')) {
    throw 'Проверить экспорты тестовой DLL'
}
$fixtures = "$base/artifacts/rust-qa/m0b/models"
& "$PSScriptRoot/Test-ComFixtures.ps1" -Fixtures $fixtures
New-Item -ItemType Directory -Path "$dir/handler" | Out-Null
Copy-Item -LiteralPath $lib,$worker -Destination "$dir/handler"
Copy-Item -LiteralPath $hostFile -Destination $dir
Get-ChildItem -LiteralPath $dir -File -Recurse | ForEach-Object {
    "$($_.Name) $((Get-FileHash -LiteralPath $_.FullName).Hash)"
} | Set-Content -LiteralPath "$dir/binaries.log"
$lines = @(& "$dir/wumo-com-probe.exe" --dll "$dir/handler/wumo_thumbnail_probe.dll" $fixtures | Tee-Object -FilePath "$dir/trace.log")
$lines
foreach ($fault in 'EarlyEnd','ExtraByte','InvalidCount') {
    if ($lines -notcontains "PASS length $fault read_fault=true bitmap=false retry=identical") {
        throw "Нет проверки размера IStream и повторного чтения после $fault"
    }
}
if (@($lines -match '^PASS queue timeout_ms=[0-9]+ stat=0 seek=0 read=0 bitmap=false retry_ms=[0-9]+ next=identical$').Count -ne 1) {
    throw 'Нет проверки очереди до чтения источника и восстановления после тайм-аута'
}
if ($lines -notcontains 'PASS DLL readers=4 fifth=busy untouched=true released=1 retry=identical' -or
    $lines -notcontains 'PASS DLL timeout references=0 reader=busy unload=deferred' -or
    $lines -notcontains 'PASS DLL load_unload=100 formats=12 failures=100 hashes=identical gdi_delta=0') {
    throw 'Сценарий DLL пройден не полностью'
}
'PASS DLL no registration' | Tee-Object -FilePath "$dir/check.log"
