#requires -Version 7.4
param([Parameter(Mandatory)][ValidatePattern('^[a-z0-9][a-z0-9-]{0,20}$')][string]$Run)
. "$PSScriptRoot/Environment.ps1"
$repo = (Resolve-Path -LiteralPath "$base/..").Path.Replace('\','/')
$commit = 'ff82f679408f3c7ccc37baf27b9f44e59e1e4017'
$root = "$qa/$Run"
New-Item -ItemType Directory -Path $root | Out-Null
$env:PIXELTHUMBS_DATA_DIR = "$root/profile"
$env:TEMP = $env:TMP = "$root/tmp"
New-Item -ItemType Directory -Path "$root/git","$root/work",$env:TEMP,$env:PIXELTHUMBS_DATA_DIR | Out-Null
git -c "safe.directory=$repo" -C $repo archive -o "$root/source.tar" $commit
tar.exe -xf "$root/source.tar" -C "$root/git"
# Копируем только дерево исходников, включая новые файлы, без артефактов и профилей.
foreach ($item in '.gitignore','Directory.Build.props','NuGet.Config','README.md','docs','scripts','src','tests') {
    $source = Get-Item -LiteralPath "$legacy/$item" -Force
    $files = if ($source.PSIsContainer) {
        Get-ChildItem -LiteralPath $source.FullName -Recurse -File -Force |
            Where-Object FullName -NotMatch '\\(bin|obj|\.vs)\\|(\.user|_wpftmp\.csproj)$'
    } else { $source }
    foreach ($file in $files) {
        $dst = Join-Path "$root/work" ([IO.Path]::GetRelativePath($legacy,$file.FullName))
        [IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($dst)) | Out-Null
        Copy-Item -LiteralPath $file.FullName -Destination $dst
    }
}
foreach ($kind in 'git','work') {
    Get-Inventory "$root/$kind" | Export-Csv -NoTypeInformation -LiteralPath "$root/$kind-source.csv"
}
# Сохраняем исходные хеши и отделяем содержательные отличия от CRLF.
$paths = (Import-Csv -LiteralPath "$root/git-source.csv","$root/work-source.csv").path | Sort-Object -Unique
$diff = foreach ($path in $paths) {
    $a = "$root/git/$path"
    $b = "$root/work/$path"
    if (!(Test-Path -LiteralPath $a)) { "added $path" }
    elseif (!(Test-Path -LiteralPath $b)) { "missing $path" }
    elseif ((Get-Fingerprint $a) -ne (Get-Fingerprint $b)) {
        if ($path -notmatch '\.(cs|md|config|xaml|csproj|props|ps1|txt|iss|manifest|gitignore|cmd|py)$' -or
            [IO.File]::ReadAllText($a).ReplaceLineEndings() -cne [IO.File]::ReadAllText($b).ReplaceLineEndings()) {
            "changed $path"
        }
    }
}
$diff | Tee-Object -FilePath "$root/differences.txt"
$vendor = "$legacy/vendor/f3d"
foreach ($path in 'bin/f3d.exe','bin/f3d.dll','bin/osmesa.dll','share/licenses/f3d/LICENSE.md',
    'share/licenses/f3d/THIRD_PARTY_LICENSES.md','share/licenses/assimp/LICENSE','share/licenses/occt/LICENSE_LGPL_21.txt') {
    if (!(Test-Path -LiteralPath "$vendor/$path" -PathType Leaf)) { throw "Нет $path" }
}
Get-Inventory $vendor | Export-Csv -NoTypeInformation -LiteralPath "$root/f3d.csv"
$setup = "$legacy/dist/Wumo-1.1.0-Setup-x64.exe"
@{
    commit = $commit
    archive = Get-Fingerprint "$root/source.tar"
    installer = Get-Fingerprint $setup
    bytes = (Get-Item -LiteralPath $setup).Length
    sdk = dotnet --version
    os = [Environment]::OSVersion.Version.ToString()
    architecture = [Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString()
    f3d = (Select-String -LiteralPath "$vendor/lib/cmake/f3d/f3dConfigVersion.cmake" -Pattern '^set\(PACKAGE_VERSION ').Line
} | ConvertTo-Json | Set-Content -LiteralPath "$root/build.json"
foreach ($kind in 'git','work') {
    $dir = (Resolve-Path -LiteralPath "$root/$kind").Path
    New-Item -ItemType Directory -Path "$dir/vendor/f3d" | Out-Null
    foreach ($part in 'bin','share') {
        Copy-Item -LiteralPath "$vendor/$part" -Destination "$dir/vendor/f3d/$part" -Recurse
    }
    Push-Location -LiteralPath $dir
    try {
        foreach ($project in 'src/PixelThumbs.App','tests/PixelThumbs.RenderChecks','tests/PixelThumbs.WorkerChecks') {
            # Фиксированный ID вместо UtcNow.Ticks. Исключаем метаданные внешнего Git.
            dotnet build $project -c Release -m:1 --disable-build-servers -p:PixelThumbsBuildId=639323690784440004 -p:EnableSourceControlManagerQueries=false -p:ContinuousIntegrationBuild=false "-p:PathMap=$dir=/_/" |
                ForEach-Object { $_.Replace($env:USERPROFILE, '%USERPROFILE%') } |
                Tee-Object -FilePath "$root/$kind-build.log" -Append
        }
    } finally { Pop-Location }
    $output = "$dir/src/PixelThumbs.App/bin/Release/net10.0-windows"
    Get-Inventory $output | Export-Csv -NoTypeInformation -LiteralPath "$root/$kind-output.csv"
    foreach ($test in 'RenderChecks','WorkerChecks') {
        $checks = "$dir/tests/PixelThumbs.$test/bin/Release/net10.0-windows"
        Get-ChildItem -LiteralPath $checks -Filter "PixelThumbs.$test.*" -File |
            Copy-Item -Destination $output
    }
}
& "$PSScriptRoot/Test-Baseline.ps1" -Run $Run
