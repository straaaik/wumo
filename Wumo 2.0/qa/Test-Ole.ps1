#requires -Version 7.4
# Без -IsolatedOle только сборка и проверка структуры запроса. Для полного
# прогона нужна отдельная тестовая учётная запись Windows 10 или 11.
param(
    [Parameter(Mandatory)][ValidatePattern('^[a-z0-9][a-z0-9-]{0,28}$')][string]$Run,
    [switch]$IsolatedOle
)
. "$PSScriptRoot/Rust.ps1"
$env:CARGO_NET_OFFLINE = 'true'
$env:CARGO_TARGET_DIR = "$base\target\com"
$root = "$base\artifacts\m1\$Run"
if (Test-Path -LiteralPath $root) { throw 'Выберите новое имя прогона' }
$manifest = 'probes/com/Cargo.toml'
cargo fmt --manifest-path $manifest -- --check
cargo clippy --locked --manifest-path $manifest --all-targets -- -D warnings
cargo build --locked --manifest-path $manifest --example ole
New-Item -ItemType Directory -Path $root | Out-Null
$ole = "$env:CARGO_TARGET_DIR\debug\examples\ole.exe"
"ole.exe $((Get-FileHash -LiteralPath $ole).Hash)" | Set-Content -LiteralPath "$root/binaries.log"
$tests = @(cargo test --locked --manifest-path $manifest --example ole | Tee-Object -FilePath "$root/logic.log")
$tests
if (!($tests -match '^test format_and_medium_negotiation_uses_index_without_ole \.\.\. ok$')) {
    throw 'Нет результата проверки запроса'
}
if (!$IsolatedOle) { 'PASS layout only, OleInitialize not called'; return }
$trace = @(& $ole --isolated-ole | Tee-Object -FilePath "$root/trace.log")
$trace
if ($trace -notcontains 'PASS OLE groups=100 issued=200 released=200 indexed=true partial=true') {
    throw 'Не подтверждено освобождение STGMEDIUM'
}
