#requires -Version 7.4
param([Parameter(Mandatory)][string]$Manifest)
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
$features = cargo tree --locked --manifest-path $Manifest -e features -i wumo-preview
if (!($features -match '^wumo-preview v') -or ($features -match 'wumo-preview feature "model-files"')) {
    throw "Сборка $Manifest не должна открывать модели по пути"
}
"PASS $Manifest no model-files feature"
