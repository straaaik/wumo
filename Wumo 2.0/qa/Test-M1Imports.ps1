#requires -Version 7.4
param([Parameter(Mandatory)][string[]]$Binary)
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
# Не полагаться на успешный запуск в среде разработки. В ней есть свои DLL.
foreach ($file in $Binary) {
    $item = Get-Item -LiteralPath $file
    $lines = & dumpbin.exe /nologo /dependents $item.FullName
    $dll = @($lines | ForEach-Object { $_.Trim() } | Where-Object { $_ -match '^[\w.-]+\.dll$' } | Sort-Object -Unique)
    if ($dll -notcontains 'kernel32.dll') {
        throw "Не удалось проверить таблицу импорта $($item.Name)"
    }
    Write-Output "$($item.Name) — $($dll -join ', ')"
    $external = $dll -match '^(?:vcruntime|msvcp|msvcr|concrt)\d+.*\.dll$'
    if ($external) {
        throw "$($item.Name) требует Visual C++ Redistributable ($($external -join ', '))"
    }
    if ($item.Name -in 'wumo-slint.exe','Wumo.exe') {
        $imports = & dumpbin.exe /nologo /imports $item.FullName
        if ($imports -match '\bGet(?:Open|Save)FileName[AW]\b') {
            throw 'В окно настроек вернулись системные диалоги выбора файла'
        }
        Write-Output 'PASS no open/save dialog imports'
    }
}
