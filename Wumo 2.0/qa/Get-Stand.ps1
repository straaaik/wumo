# Состав стенда без идентификаторов пользователя, ПК, дисков и устройств.
[CmdletBinding()]
param([ValidatePattern('^[a-zA-Z0-9-]+$')][string]$Id='stand')
$ErrorActionPreference = 'Stop'
$root = "$PSScriptRoot/../artifacts/rust-qa"
New-Item -ItemType Directory -Force -Path $root | Out-Null
if (Test-Path -LiteralPath "$root/$Id.json") { throw 'Выберите новый идентификатор -Id.' }
@{
    os = Get-CimInstance Win32_OperatingSystem | Select-Object Caption,Version,BuildNumber
    cpu = Get-CimInstance Win32_Processor | Select-Object Name,NumberOfLogicalProcessors
    gpu = Get-CimInstance Win32_VideoController | Select-Object Name,DriverVersion
    ram = (Get-CimInstance Win32_ComputerSystem).TotalPhysicalMemory
    disk = Get-CimInstance Win32_DiskDrive | Select-Object Model,MediaType
    power = powercfg.exe /getactivescheme
} | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath "$root/$Id.json"
