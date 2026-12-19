#requires -Version 7.4
# Только копия F3D и десять заранее известных примеров M0. Не подключается к Проводнику.
param(
    [Parameter(Mandatory)][ValidatePattern('^[a-z0-9][a-z0-9-]{0,28}$')][string]$Run,
    [ValidatePattern('^[a-z0-9][a-z0-9-]{0,28}$')][string]$ReuseKit,
    [switch]$StageOnly,
    [switch]$DisposableVm,
    [switch]$BoundaryOnly,
    [switch]$Offline
)
if ($StageOnly -and ($ReuseKit -or $DisposableVm -or $BoundaryOnly)) {
    throw 'Проверка временных файлов запускается отдельно от проверки AppContainer'
}
if (!$StageOnly -and !$DisposableVm) {
    throw 'Для проверки временных файлов укажите -StageOnly. Полный прогон с -DisposableVm разрешён только в выделенной ВМ'
}
. "$PSScriptRoot/Rust.ps1"
if ($Offline) { $env:CARGO_NET_OFFLINE='true' }
$dir = "$base/artifacts/m1/$Run"
if (Test-Path -LiteralPath $dir) { throw 'Выберите новое имя прогона' }
$inputRoot = "$base/artifacts/rust-qa/m0b"
$old = "$inputRoot/git/src/PixelThumbs.App/bin/Release/net10.0-windows"
$csv = "$inputRoot/git-output.csv"
$json = "$PSScriptRoot/fixtures.json"
function Assert-RegularPath([string]$Path) {
    $item = Get-Item -LiteralPath $Path -Force
    if (($item.Attributes -band [IO.FileAttributes]::ReparsePoint) -or $item.LinkType) {
        throw 'В цепочке пути обнаружена ссылка или точка повторной обработки'
    }
}
function Assert-PlainTree([string]$Path) {
    $node = [IO.Path]::GetFullPath($Path)
    while ($node) {
        Assert-RegularPath $node
        $node = [IO.Path]::GetDirectoryName($node)
    }
}
Assert-PlainTree "$base/artifacts/m1"
if (!$StageOnly -and !$BoundaryOnly) {
    Assert-PlainTree "$old/f3d"
    Assert-PlainTree "$inputRoot/models"
    Assert-PlainTree $csv
    Assert-PlainTree $json
    if ((Get-FileHash -LiteralPath $csv).Hash -ne 'CCC22E80EEA27C0AA34E66B2A3B2514CEC5D527D8C5F7FEFA8FE53AC4CE92105' -or
        (Get-FileHash -LiteralPath $json).Hash -ne 'B76259266872A94261B720A9B3D96E014B51A9098975E05603C4D2D6FD0A0937') {
        throw 'Не совпадает опись эталона M0 или набора входов'
    }
    $kit = @(Import-Csv -LiteralPath $csv | Where-Object path -Like 'f3d/*')
    if ($kit.Count -ne 249) { throw 'Неполный комплект F3D' }
    $types = 'step','stp','iges','igs','fbx'
    $models = Get-Content -LiteralPath $json -Raw | ConvertFrom-Json
}
$locks = [Collections.Generic.List[IO.FileStream]]::new()
function Protect-TestFile([string]$Path,[long]$Length,[string]$Sha) {
    Assert-RegularPath $Path
    $stream = [IO.File]::Open($Path,'Open','Read','Read')
    $locks.Add($stream)
    if ($stream.Length -ne $Length -or (Get-FileHash -InputStream $stream).Hash -ne $Sha) {
        throw "Отличается контрольная сумма $([IO.Path]::GetFileName($Path))"
    }
}
function Test-KitMembers([string]$Root) {
    $todo = [Collections.Generic.Stack[string]]::new()
    $todo.Push("$Root/f3d")
    $list = [Collections.Generic.HashSet[string]]::new([StringComparer]::Ordinal)
    while ($todo.Count -gt 0) {
        $path = $todo.Pop()
        Assert-RegularPath $path
        foreach ($item in Get-ChildItem -LiteralPath $path -Force) {
            if ($item.PSIsContainer) { $todo.Push($item.FullName) }
            else {
                $rel = [IO.Path]::GetRelativePath($Root,$item.FullName).Replace('\','/')
                if (!$list.Add($rel)) { throw 'Повтор в описи F3D' }
            }
        }
    }
    if ($list.Count -ne $kit.Count) { throw 'Лишний или отсутствующий файл F3D' }
    foreach ($entry in $kit) {
        if (!$list.Contains($entry.path)) { throw "Нет файла F3D $($entry.path)" }
        Protect-TestFile "$Root/$($entry.path)" $entry.bytes $entry.sha256
    }
}
cargo test --locked -p wumo-preview --example cad_probe
cargo build --locked --release -p wumo-preview --example cad_probe
New-Item -ItemType Directory -Path $dir | Out-Null
function New-IsolatedQaFolder([ValidateSet('slots','runner','f3d')][string]$Name) {
    $folder = "$dir/$Name"
    New-Item -ItemType Directory -Path $folder | Out-Null
    Assert-PlainTree $folder
    $acl = Get-Acl -LiteralPath $folder
    $rule = [Security.AccessControl.FileSystemAccessRule]::new(
        $sid,'ReadAndExecute','ContainerInherit,ObjectInherit','None','Allow')
    $acl.AddAccessRule($rule)
    Set-Acl -LiteralPath $folder -AclObject $acl
    if (!(Get-Acl -LiteralPath $folder).Sddl.Contains(";;;$sid)")) {
        throw "Нет разрешения для тестового контейнера в $Name"
    }
}
try {
    $kitId = if ($ReuseKit) { $ReuseKit } else { $Run }
    $client = "$dir/cad_probe.exe"
    [IO.File]::Copy("$base/target/release/examples/cad_probe.exe",$client,$false)
    $hash = (Get-FileHash -LiteralPath $client).Hash
    Protect-TestFile $client (Get-Item -LiteralPath $client).Length $hash
    if ($StageOnly) {
        New-Item -ItemType Directory -Path "$dir/slots","$dir/case-8","$dir/case-9" | Out-Null
        [IO.File]::WriteAllBytes("$dir/case-8/input.igs",[byte[]]@())
        [IO.File]::WriteAllText("$dir/case-9/input.fbx",'fixture')
        [IO.File]::WriteAllText("$dir/stage-only.log",'fixture')
        $lines = @(& $client --test-stage | Tee-Object -FilePath "$dir/trace.log")
        $lines
        if ($lines -notcontains 'PASS stage write=denied rename=denied collision=denied cleanup=ok' -or
            $lines -notcontains 'PASS stage parallel=2 sibling=protected reuse=ok' -or
            $lines -notcontains 'PASS stage empty=denied partial_copy=removed sibling=protected' -or
            $lines -notcontains 'PASS stage parent_exit=43 original=unchanged temp_entries=0' -or
            @(Get-ChildItem -LiteralPath "$dir/slots" -Force).Count -ne 0) {throw 'Ошибка очистки временных моделей'}
        return
    }
    $sidText = & $client --sid $kitId
    if ($sidText -notmatch '^S-1-15-2-([0-9]+-){6}[0-9]+$') { throw 'Неверный SID тестового контейнера' }
    $sid = [Security.Principal.SecurityIdentifier]::new($sidText)
    $kitId | Set-Content -LiteralPath "$dir/kit-id.log" -Encoding ascii
    Protect-TestFile "$dir/kit-id.log" (Get-Item -LiteralPath "$dir/kit-id.log").Length (Get-FileHash -LiteralPath "$dir/kit-id.log").Hash
    New-IsolatedQaFolder runner
    [IO.File]::Copy($client,"$dir/runner/canary.exe",$false)
    [IO.File]::WriteAllText("$dir/runner/inside.dat",'inside')
    [IO.File]::WriteAllText("$dir/outside.dat",'outside')
    Protect-TestFile "$dir/runner/canary.exe" (Get-Item -LiteralPath $client).Length $hash
    $expectedBoundary = 'PASS LPAC identity=verified capabilities=0 outside=denied write=denied loopback=denied'
    if ($BoundaryOnly) {
        $lines = @(& $client --vm-boundary | Tee-Object -FilePath "$dir/boundary.log")
        $lines
        if ($lines -notcontains $expectedBoundary -or $lines -notcontains 'PASS vm profile=removed') {
            throw 'Проверка изоляции не завершена'
        }
        return
    }
    Test-KitMembers $old
    # Повторный запуск использует прежний комплект только после полной повторной сверки.
    $kitRoot = $dir
    if ($ReuseKit) {
        $kitRoot = "$base/artifacts/m1/$ReuseKit"
        Assert-PlainTree "$kitRoot/f3d"
    } else {
        New-IsolatedQaFolder f3d
        foreach ($entry in $kit) {
            $dest = "$dir/$($entry.path)"
            [IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($dest)) | Out-Null
            [IO.File]::Copy("$old/$($entry.path)",$dest,$false)
        }
    }
    Test-KitMembers $kitRoot
    # Отказы до запуска проверяем на отдельном неполном наборе без исполняемых файлов.
    New-Item -ItemType Directory -Path "$dir/incomplete/f3d/bin" | Out-Null
    $rejected = $false
    try { Test-KitMembers "$dir/incomplete" } catch {
        if ($_.Exception.Message -ne 'Лишний или отсутствующий файл F3D') { throw }
        $rejected = $true
    }
    if (!$rejected) { throw 'Принят неполный комплект' }
    $dummy="$dir/incomplete/f3d/bin/wrong.dat"
    [IO.File]::WriteAllBytes($dummy,[byte[]]@(1,2,3))
    $rejected = $false
    try { Protect-TestFile $dummy 3 ('0' * 64) } catch {
        if ($_.Exception.Message -ne 'Отличается контрольная сумма wrong.dat') { throw }
        $rejected = $true
    }
    if (!$rejected) { throw 'Принята неверная контрольная сумма' }
    "PASS missing=blocked wrong_hash=blocked before_launch=true kit=$kitId" | Tee-Object -FilePath "$dir/guards.log"
    New-IsolatedQaFolder slots
    foreach ($i in (0..9)+(14..24)) {
        $ext = $types[$i % 5]
        $valid = $i -in (4..9) -or $i -in (15..19)
        $id = if ($valid) { "f3d-$ext" } else { "invalid-$ext" }
        if ($i -ge 15) { $ext = $ext.ToUpperInvariant() }
        $entry = @($models | Where-Object Id -EQ $id)
        if ($entry.Count -ne 1) { throw "Нет примера $id" }
        $source = "$inputRoot/models/$($entry[0].Path)"
        $dest = "$dir/case-$i/input.$ext"
        Protect-TestFile $source $entry[0].Bytes $entry[0].Sha256
        New-Item -ItemType Directory -Path "$dir/case-$i" | Out-Null
        [IO.File]::Copy($source,$dest,$false)
        Protect-TestFile $dest $entry[0].Bytes $entry[0].Sha256
    }
    "PASS F3D source=249 copy=249 bytes=$(($kit | Measure-Object -Property bytes -Sum).Sum) inputs=21 cad_probe.exe=$hash" |
        Tee-Object -FilePath "$dir/verified-qa-inputs.log"
    $lines = @(& $client --vm-check | Tee-Object -FilePath "$dir/trace.log")
    $lines
    if ($lines -notcontains $expectedBoundary -or $lines -notcontains 'PASS vm profile=removed' -or
        @($lines -match '^FRAME ').Count -ne 10 -or @($lines -match '^PASS .*observed=true .*active=0 temp_entries=0 ').Count -ne 23 -or
        $lines -notcontains 'PASS parent_exit=41 active_at_exit=f3d.exe staged_model=removed' -or
        $lines -notcontains 'PASS worker_exit=42 timeout=forced staged_models=removed' -or
        @(Get-ChildItem -LiteralPath "$dir/slots" -Force).Count -ne 0 -or
        $lines -notcontains 'PASS CAD aliases=identical uppercase=identical isolation=lpac_job') { throw 'Неполный прогон F3D' }
    Test-KitMembers $kitRoot
    'PASS result=10 failed_inputs=10 cancelled=1 kit=unchanged' | Tee-Object -FilePath "$dir/check.log"
} finally {
    foreach ($stream in $locks) { $stream.Dispose() }
}
