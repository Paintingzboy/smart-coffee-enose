<#
Demo OTA lewat Wi-Fi (firmware teknologi-io-t-a). Tidak menyimpan kredensial ke berkas.

Langkah (jalankan dari folder repo, PowerShell):
  1) Flash firmware versi awal ke papan:
       .\tools\demo_ota.ps1 -Aksi flash -Port COM11
  2) Bangun versi baru, unggah, dan mulai kampanye OTA:
       .\tools\demo_ota.ps1 -Aksi kirim -Versi 1.0.2
  3) Lihat riwayat status OTA:
       .\tools\demo_ota.ps1 -Aksi riwayat

Yang dibutuhkan (diisi saat diminta, atau lewat variabel lingkungan):
  WIFI_SSID, WIFI_PASS   Wi-Fi 2,4 GHz untuk papan
  TB_TOKEN               access token device DAQ01 di ThingsBoard
  OPERATOR_KEY           kunci operator backend (sama dengan di Railway)
#>
param(
    [Parameter(Mandatory)][ValidateSet('flash', 'kirim', 'riwayat')][string]$Aksi,
    [string]$Port = 'COM11',
    [string]$Versi,
    [string]$Backend = 'https://smart-coffee-enose-production.up.railway.app',
    [string]$Device = 'DAQ01',
    [string]$TargetDir = 'C:\t'
)
$ErrorActionPreference = 'Stop'
$firmware = Join-Path $PSScriptRoot '..\firmware' | Resolve-Path
$elf = Join-Path $TargetDir 'xtensa-esp32s3-espidf\release\teknologi-io-t-a'

function Minta($nama, [switch]$Rahasia) {
    $nilai = [Environment]::GetEnvironmentVariable($nama)
    if ($nilai) { return $nilai }
    if ($Rahasia) {
        $s = Read-Host "Isi $nama" -AsSecureString
        return [Runtime.InteropServices.Marshal]::PtrToStringAuto([Runtime.InteropServices.Marshal]::SecureStringToBSTR($s))
    }
    return Read-Host "Isi $nama"
}

function Bangun {
    $env:WIFI_SSID = Minta 'WIFI_SSID'
    $env:WIFI_PASS = Minta 'WIFI_PASS' -Rahasia
    $env:TB_TOKEN = Minta 'TB_TOKEN' -Rahasia
    $env:DEVICE_ID = $Device
    & (Join-Path $firmware 'build-d1-windows.ps1') -Network -TargetDir $TargetDir
    if ($LASTEXITCODE -ne 0) { throw 'Build firmware gagal' }
}

switch ($Aksi) {
    'flash' {
        Bangun
        espflash flash --port $Port --partition-table (Join-Path $firmware 'partitions.csv') --monitor $elf
    }
    'kirim' {
        if (-not $Versi) { throw 'Isi -Versi, misalnya 1.0.2 (harus lebih tinggi dari yang terpasang)' }
        $toml = Join-Path $firmware 'Cargo.toml'
        $lock = Join-Path $firmware 'Cargo.lock'
        $cadanganToml = Get-Content $toml -Raw
        $cadanganLock = Get-Content $lock -Raw
        try {
            # versi firmware diambil dari Cargo.toml; Cargo.lock ikut diubah agar --locked lolos
            $lama = [regex]::Match($cadanganToml, '(?m)^version\s*=\s*"([^"]+)"').Groups[1].Value
            ($cadanganToml -replace '(?m)^version\s*=\s*"[^"]+"', "version = `"$Versi`"") | Set-Content $toml -NoNewline
            ($cadanganLock -replace '(name = "teknologi-io-t-a"\r?\nversion = )"[^"]+"', "`$1`"$Versi`"") | Set-Content $lock -NoNewline
            Bangun
        } finally {
            $cadanganToml | Set-Content $toml -NoNewline
            $cadanganLock | Set-Content $lock -NoNewline
        }
        $bin = Join-Path $TargetDir "firmware-$Versi.bin"
        espflash save-image --chip esp32s3 --flash-size 16mb $elf $bin
        $sha = (Get-FileHash $bin -Algorithm SHA256).Hash.ToLower()
        Write-Output "Versi lama $lama -> baru $Versi, SHA-256 $sha"
        $kunci = Minta 'OPERATOR_KEY' -Rahasia
        curl.exe -sS -X POST "$Backend/api/iot5/ota/campaign" -H "X-Operator-Key: $kunci" `
            -F "device_id=$Device" -F "version=$Versi" -F "sha256=$sha" -F "file=@$bin"
        Write-Output "`nKampanye dimulai. Pantau di dashboard > Update OTA atau jalankan -Aksi riwayat"
    }
    'riwayat' {
        $kunci = Minta 'OPERATOR_KEY' -Rahasia
        curl.exe -sS "$Backend/api/iot5/ota/history" -H "X-Operator-Key: $kunci"
    }
}
