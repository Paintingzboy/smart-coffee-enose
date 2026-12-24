param(
    [string]$TargetDir = 'C:\t',
    [switch]$Offline,
    [switch]$AccessPoint,
    [switch]$Bluetooth,
    [switch]$Network,
    [switch]$ReplayDemo
)

$ErrorActionPreference = 'Stop'
$oldPath = $env:Path
$oldTarget = $env:CARGO_TARGET_DIR
$oldSdkDefaults = $env:ESP_IDF_SDKCONFIG_DEFAULTS
$proxyDir = Join-Path $PSScriptRoot 'target\ldproxy-windows'
$proxyPath = Join-Path $proxyDir 'ldproxy.exe'
$source = Join-Path $PSScriptRoot 'tools\ldproxy_windows.rs'

Push-Location -LiteralPath $PSScriptRoot
try {
    if (@($AccessPoint, $Bluetooth, $Network).Where({ $_.IsPresent }).Count -gt 1) { throw 'Pilih satu mode firmware' }
    if ($ReplayDemo -and -not $Network) { throw 'Gunakan -Network bersama -ReplayDemo' }
    New-Item -ItemType Directory -Force -Path $proxyDir | Out-Null
    rustc +stable --edition 2021 -O $source -o $proxyPath
    if ($LASTEXITCODE -ne 0) { throw 'Gagal mengompilasi linker proxy untuk Windows' }

    $env:Path = "$proxyDir;$oldPath"
    $env:CARGO_TARGET_DIR = $TargetDir
    $bin = 'teknologi-io-t-a'
    $feature = 'd1_replay_only'
    if ($AccessPoint) {
        if ($env:COFFEESENSE_AP_PASS -notmatch '^[ -~]{8,63}$') {
            throw 'Isi COFFEESENSE_AP_PASS dengan 8-63 karakter ASCII sebelum build mode access point'
        }
        $bin = 'd1-access-point'
        $feature = 'd1_access_point'
        $env:ESP_IDF_SDKCONFIG_DEFAULTS = 'sdkconfig.defaults;sdkconfig.defaults.ap'
    }
    if ($Bluetooth) {
        $bin = 'd1-ble'
        $feature = 'd1_ble'
        $env:ESP_IDF_SDKCONFIG_DEFAULTS = 'sdkconfig.defaults;sdkconfig.defaults.ble'
    }
    $cargoArgs = @('build', '--release', '--locked', '--bin', $bin, '--features', $feature)
    if ($Network) { $cargoArgs = @('build', '--release', '--locked', '--bin', $bin) }
    if ($ReplayDemo) { $cargoArgs += @('--features', 'd1_replay_demo') }
    if ($Offline) { $cargoArgs += '--offline' }
    cargo @cargoArgs
    if ($LASTEXITCODE -ne 0) { throw 'Build release D1 gagal' }

    $artifact = Join-Path $TargetDir "xtensa-esp32s3-espidf\release\$bin"
    if (-not (Test-Path -LiteralPath $artifact -PathType Leaf)) {
        throw "ELF tidak ditemukan di $artifact"
    }
    Write-Output "ELF D1: $artifact"
} finally {
    $env:Path = $oldPath
    $env:CARGO_TARGET_DIR = $oldTarget
    $env:ESP_IDF_SDKCONFIG_DEFAULTS = $oldSdkDefaults
    Pop-Location
}
