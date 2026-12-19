#requires -Version 7.4
# По умолчанию вызываются только методы разметки в памяти. Ключ -IsolatedDpapi
# предназначен для отдельного тестового пользователя Windows или виртуальной машины.
param(
    [Parameter(Mandatory)][ValidatePattern('^[a-z0-9][a-z0-9-]{0,28}$')][string]$Run,
    [switch]$IsolatedDpapi
)
. "$PSScriptRoot/Environment.ps1"
. "$PSScriptRoot/Rust.ps1"
$env:CARGO_NET_OFFLINE = 'true'
$root = "$base/artifacts/m1/$Run"
if (Test-Path -LiteralPath $root) { throw 'Выберите новое имя прогона' }
$legacySource = "$qa/m0b/git/src/PixelThumbs.App/ClipboardHistory"
$sourceHashes = @{
    'HistoryJournal.cs' = '957110BF825E8EEF24E2399AD1E4046086BD88B729A07CD1AD47DDAC5514486D'
    'HistoryStore.cs' = '78775A322A20521F22265CF0BDAFE86ED509D07F863DBA15351EACC0F2C254A1'
}
foreach ($name in $sourceHashes.Keys) {
    if ((Get-Fingerprint "$legacySource/$name") -ne $sourceHashes[$name]) {
        throw "Исходник эталона M0 изменился. Проверьте $name"
    }
}
New-Item -ItemType Directory -Path "$root/probe" | Out-Null
foreach ($name in $sourceHashes.Keys) {
    Copy-Item -LiteralPath "$legacySource/$name" -Destination "$root/probe"
    "$name $($sourceHashes[$name])" | Add-Content -LiteralPath "$root/inputs.log"
}
Copy-Item -LiteralPath "$PSScriptRoot/JournalProbe/Probe.csproj","$PSScriptRoot/JournalProbe/Program.cs" -Destination "$root/probe"
Copy-Item -LiteralPath "$qa/m0b/git/NuGet.Config" -Destination "$root/probe"
cargo build --locked -p wumo-clipboard --example wsc1_layout
$rust = "$base/target/debug/examples/wsc1_layout.exe"
dotnet build "$root/probe/Probe.csproj" --configfile "$root/probe/NuGet.Config" -m:1 --disable-build-servers -c Release
$client = "$root/probe/bin/Release/net10.0/Probe.dll"
"Probe.dll $(Get-Fingerprint $client)","wsc1_layout.exe $(Get-Fingerprint $rust)" | Add-Content -LiteralPath "$root/inputs.log"
$mode = if ($IsolatedDpapi) { 'isolated-dpapi' } else { 'layout' }
Push-Location -LiteralPath $root
try {
    $lines = @(dotnet $client $rust $mode | Tee-Object -FilePath "$root/trace.log")
    $lines
    if ($lines -notcontains "PASS 1.1.0 -> Rust -> 1.1.0 mode=$mode paths=2 payloads=2 timestamp=true indexed=true") {
        throw 'Нет подтверждения обратного чтения'
    }
    $files = @(Get-ChildItem -LiteralPath $root -File -Filter '*.dat')
    if ($files.Count -ne (2 * [int]$IsolatedDpapi.IsPresent)) { throw 'Неожиданное число журналов' }
    if (Get-ChildItem -LiteralPath $root -Filter '*.tmp' -File) { throw 'Не убран временный журнал' }
} finally {
    Pop-Location
}
