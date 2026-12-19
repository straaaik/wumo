#requires -Version 7.4
# Для проверки настроек используется только Slint MinimalSoftwareWindow.
param(
    [Parameter(Mandatory)][ValidatePattern('^[a-z0-9][a-z0-9-]{0,28}$')][string]$Run,
    [ValidatePattern('^preview(-[a-z0-9]+)*$')][string]$Package = 'preview-parts'
)
. "$PSScriptRoot/Rust.ps1"
$env:CARGO_NET_OFFLINE = 'true'
$env:CARGO_TARGET_DIR = "$base\target\slint-release"
$env:SLINT_EMBED_RESOURCES = 'true'
& "$PSScriptRoot/Test-SampleSource.ps1" -Manifest probes/slint/Cargo.toml
$dir = "$base/artifacts/m1/$Run"
if (Test-Path -LiteralPath $dir) { throw 'Выберите новое имя прогона' }
$env:WUMO_QA_WORKER = (Resolve-Path -LiteralPath "$base/artifacts/m1/$Package/wumo-render.exe").Path
$env:WUMO_QA_DIR = (New-Item -ItemType Directory -Path $dir).FullName
$lines = @(cargo test --manifest-path probes/slint/Cargo.toml --release --locked --bin wumo-slint thumbnail_settings_in_memory -- --ignored --nocapture |
    Tee-Object -FilePath "$dir/trace.log")
$lines
if (!($lines -match '^PASS settings sample only,')) { throw 'Нет результата теста миниатюры' }
foreach ($scale in 100,125,150,175,200) {
    foreach ($size in 'settings','narrow') {
        $bitmap = [System.Drawing.Bitmap]::new("$dir/$size-$scale.png")
        try {
            $w,$h = if ($size -eq 'settings') { 1224,702 } else { 606,416 }
            if ([Math]::Abs($bitmap.Width - $w*$scale/100) -gt 1 -or [Math]::Abs($bitmap.Height - $h*$scale/100) -gt 1) {
                throw "Размер $size при $scale%"
            }
        } finally { $bitmap.Dispose() }
    }
}
"PASS no model-files feature","PASS 10 settings snapshots","Worker $((Get-FileHash -LiteralPath $env:WUMO_QA_WORKER).Hash)" | Tee-Object -FilePath "$dir/check.log"
