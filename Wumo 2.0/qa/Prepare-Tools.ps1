#requires -Version 7.4
# Необязательно. Автономный комплект для M0 на Windows x64 без rustup и Visual Studio.
# Нет системной установки. Нужны tar.exe и PowerShell 7.4+.
param([switch]$Offline)
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
$tools = Join-Path $PSScriptRoot '../artifacts/tools'
New-Item -ItemType Directory -Force -Path $tools | Out-Null
Push-Location -LiteralPath $tools
try {
    function Get-VerifiedArchive([string]$File, [string]$Url, [string]$Sha256) {
        if (!(Test-Path -LiteralPath $File)) {
            if ($Offline) { throw "Нет файла $File" }
            Invoke-WebRequest -Uri $Url -OutFile $File -TimeoutSec 300
        }
        if ((Get-FileHash -LiteralPath $File).Hash -ne $Sha256) { throw "Неверная сумма $File" }
        Write-Output "SHA-256 OK $File"
    }
    # static.rust-lang.org/dist/2026-11-27/channel-rust-stable.toml
    $rust = @{
        rustc = '89d7f3846c892f5c025dfbb8b9a0291895cf51c80441b9e9e4a1139b7218ea6c'
        'rust-std' = 'd0c5ef973943cc926f5d57716ffbaec82f94f30557da4607a668ba9b09b922a6'
        clippy = '78502889fbea917ea9facd92a7a6dda57126740da06b3ebab67fb1ad6e4bfb57'
        cargo = '2b11b1e1838b7a4725d3a1c9a8ada9224725a288a7aefaa2f63a172f2428fc1c'
        rustfmt = 'da68c5a10f0dab0bdedde5f7772b146b3baf5fdfa2418a61624157a3995eba5f'
    }
    foreach ($part in $rust.Keys) {
        Get-VerifiedArchive "$part.tar.xz" "https://static.rust-lang.org/dist/2026-11-27/$part-1.100.1-x86_64-pc-windows-msvc.tar.xz" $rust[$part]
    }
    $vc = @{
        'CRT.x64.Desktop.base' = 'f01f701a7bcd9587a340898c851424f6a52bb913a70c185ff0d5bf0288c5831a'
        'CRT.x64.Store.base' = '9135b03c0df53c7a0aa9bef7230a1c2ff4263a0ee7baa7e419d034f484f6bb56'
        'Tools.HostX64.TargetX64.base' = 'fb0eb9097fcac86ae264917fa543aecb6ab88c6656f29d912de56bfde802c541'
        'Tools.HostX64.TargetX64.Res.base' = 'aa79883c5534acad5f506f66a6e4f40c0a1f89b6867c3733d82583c34d7f0b30'
    }
    foreach ($id in $vc.Keys) {
        $path = if ($id.StartsWith('CRT')) { '67cf767c-5e71-47c2-a54a-cd5631e28942' } else { '68398668-2749-47a9-a7be-0f777acfa4bf' }
        $file = "Microsoft.VC.14.44.17.14.$id.vsix"
        $remote = $file.Replace('Res.base.vsix','Res.base.enu.vsix')
        Get-VerifiedArchive $file "https://download.visualstudio.microsoft.com/download/pr/$path/$($vc[$id])/$remote" $vc[$id]
    }
    Get-VerifiedArchive 'sdk.zip' 'https://api.nuget.org/v3-flatcontainer/microsoft.windows.sdk.cpp.x64/10.0.26100.9457/microsoft.windows.sdk.cpp.x64.10.0.26100.9457.nupkg' '52bd17c63d3b6d268f385c358f34d0eb595b9c1deb3273855abd2ec5c095d132'
    New-Item -ItemType Directory -Force -Path rust,vc,sdk | Out-Null
    foreach ($part in $rust.Keys) {
        tar.exe -xf "$part.tar.xz" -C rust --strip-components 2 --include "*/$part*/*"
    }
    foreach ($id in $vc.Keys) {
        tar.exe -xf "Microsoft.VC.14.44.17.14.$id.vsix" -C vc --strip-components 5 --include 'Contents/VC/Tools/MSVC/*/*'
    }
    tar.exe -xf sdk.zip -C sdk
    foreach ($name in 'cl.exe','link.exe') {
        $signature = Get-AuthenticodeSignature -LiteralPath "vc/bin/Hostx64/x64/$name"
        if ($signature.Status -ne 'Valid' -or $signature.SignerCertificate.Subject -notlike 'CN=Microsoft Corporation,*') {
            throw "Не подтверждена подпись Microsoft у $name"
        }
    }
} finally { Pop-Location }
