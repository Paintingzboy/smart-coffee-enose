# Firmware ESP32-S3 — Dashboard Kelas C (CoffeeSense)

Firmware Rust untuk menghubungkan e-nose ESP32-S3 ke backend & dashboard Kelas C
(`coffee-cloud-backend-main`, Azure App Service). Pembacaan sensor sama dengan firmware Kelas A
(`../../kelas A/firmware`): 2× ADS1115 (8 sensor MOS), DHT22, sesi 500 s @ 1 Hz, fitur, TinyML.

```
ESP32-S3 ──MQTT 1883──► broker.emqx.io ──► backend Kelas C (Azure) ──► Azure SQL ──► dashboard
   │  hasil sesi: coffee/telemetry            ▲
   │  perintah  : coffee/command/<ID> ◄───────┘
   ├──MQTT 8883 (TLS)──► ThingsBoard Cloud EU   ← OTA firmware (unduh per potongan)
   └──HTTPS──► heartbeat 5 s + ack perintah     ← backend Kelas C hanya punya jalur HTTP untuk ini
```

## Yang dikirim

| Kapan | Jalur | Isi |
|---|---|---|
| Tiap 5 s | `POST /api/devices/<ID>/heartbeat` | status, firmware, IP/RSSI, 8 tegangan live, T/RH, progres sesi, OTA |
| Akhir sesi (500 s) | **hanya** MQTT `coffee/telemetry` | `device_id, predicted_class, confidence, session_id, temperature, humidity, co2, voc, nh3, c6h6` |
| Setelah perintah | `POST /api/devices/<ID>/ack` | konfirmasi + nilai zero baseline |
| Saat OTA | MQTT ThingsBoard `v1/devices/me/telemetry` | `fw_state` (DOWNLOADING → … → UPDATED) |

Hasil sesi **tidak pernah** dikirim lewat HTTP (syarat dosen). Firmware mengecek `/api/status`
tiap 60 s: selama `mqtt.configured = false`, hasil **ditahan di ESP32** (maks. 100 hasil) dan
dikirim otomatis begitu MQTT backend aktif. Heartbeat & ack tetap HTTP karena backend Kelas C
tidak menyediakan jalur MQTT untuk keduanya.

### ⚠️ Kolom gas berisi tegangan (V), bukan ppm

Sensor MOS tidak dikalibrasi ke konsentrasi (handbook 8.3, 9.1), jadi kolom gas diisi **tegangan
rata-rata jendela late (400–500 s)** dari sensor yang paling relevan:

| Kolom dashboard | Sensor | Target gas nominal |
|---|---|---|
| `co2` | S4 MQ-135 | CO₂, CO, amonia |
| `nh3` | S6 TGS2602 | amonia, VOC berbau |
| `voc` | S8 TGS2620 | alkohol, uap pelarut |
| `c6h6` | S1 MQ-3 | benzena, alkohol, aldehida |

**Kelas C perlu mengganti label "ppm" menjadi "V"** di dashboard. Pemetaan bisa diubah di
`src/config.rs` (`CH_CO2`, `CH_NH3`, `CH_VOC`, `CH_C6H6`). Ke-8 tegangan lengkap tetap terlihat
di halaman perangkat (dari heartbeat).

Sebelum model Edge Impulse ditanam, `predicted_class = "CAPTURE_ONLY"` dan `confidence = 0`.

## Yang harus diatur Kelas C (sekali saja)

Azure Portal → App Service `coffeesense-api-its` → **Settings → Environment variables** → tambah:

```
MQTT_HOST = broker.emqx.io
MQTT_PORT = 1883
```

Simpan → App Service restart. Cek `https://<app>/api/status` → `"mqtt":{"configured":true}`.
**Sampai itu dilakukan, hasil sesi tidak masuk ke database Kelas C** (ditahan di ESP32;
log serial: `MQTT BELUM aktif … hasil sesi ditahan`).

> broker.emqx.io adalah broker publik: siapa pun bisa membaca/mengirim ke topik `coffee/...`.
> Cukup untuk tugas kuliah; untuk produksi pakai broker dengan username/password
> (`MQTT_USERNAME`/`MQTT_PASSWORD` di firmware & backend).

## Build & flash

Memakai ulang ESP-IDF yang sudah diunduh firmware Kelas A (`../../firmware/.embuild`),
jadi build pertama ±5 menit, bukan 1 jam. Folder `firmware/` Kelas A harus ada.

```powershell
cd "D:\Programming\smart-coffee-enose\Kelas C\firmware-kelas-c"
$env:DEVICE_ID = "ESP32-S3-DAQ02"        # opsional, default ESP32-S3-DAQ02
$env:TB_TOKEN  = "<access token device ThingsBoard board ini>"   # untuk OTA
cargo build --release
espflash flash --monitor --partition-table partitions.csv C:\t\xtensa-esp32s3-espidf\release\enose-kelas-c
```

Variabel opsional saat build: `TB_TOKEN` (kosong = OTA nonaktif), `WIFI_SSID`, `WIFI_PASS`, `SERVER_URL`, `MQTT_URL`,
`MQTT_USERNAME`, `MQTT_PASSWORD`, `WARMUP_S` (default 60), `AUTO_START_MIN` (default 0 = mati),
`ALLOW_MISSING_SENSORS=1` (uji tanpa sensor; hasil ditandai REJECT).

Bila build gagal dengan error `wchar_t`, lihat `CATATAN.md` bagian 4 di folder utama.

Log normal setelah menyala:
```
WiFi tersambung: Ok(192.168.x.x)
MQTT tersambung ke mqtt://broker.emqx.io:1883
MQTT: berlangganan perintah di 'coffee/command/ESP32-S3-DAQ02'
ThingsBoard MQTT tersambung (mqtts://mqtt.eu.thingsboard.cloud:8883)
Backend Kelas C: MQTT aktif → hasil sesi dikirim lewat MQTT   (atau: BELUM aktif → ditahan)
Terhubung ke backend Kelas C (https://coffeesense-api-its-…)
```

## Memulai sesi pengukuran (500 s)

Dashboard Kelas C tidak punya tombol "Mulai rekam", jadi sesi dimulai dengan salah satu cara:

1. **Tombol BOOT** di board — tekan sekali = mulai; tekan lagi saat merekam = hentikan.
2. **Serial monitor** — ketik `START` (atau `START|MS-ARABICA-01` untuk ID sesi sendiri),
   `STOP`, `ZERO` (zero baseline).
3. **Perintah server** `start` — Kelas C bisa menambah tombol yang memanggil
   `POST /api/devices/<ID>/commands` dengan body `{"type":"start","session_id":"..."}`.
4. **Otomatis** — build dengan `$env:AUTO_START_MIN="30"` → sesi baru tiap 30 menit saat idle.

Sesi hanya bisa dimulai setelah warm-up selesai (60 s setelah menyala; SOP: ≥30 menit).
Data mentah 1 Hz tidak disimpan backend Kelas C — tetap dicetak sebagai `RAW_CSV` di serial.

## Perintah dari dashboard Kelas C

| Tombol | Perintah | Aksi firmware |
|---|---|---|
| Set zero baseline | `zero_baseline` | rata-rata 10 s udara bersih → ack berisi 8 nilai |
| Cek firmware baru | `check_ota` | cek paket OTA di ThingsBoard sekarang |
| Reboot | `reboot` | ack lalu restart |
| — | `stop`, `start`, `set_config` | hentikan / mulai sesi / ubah interval sampling |

## OTA lewat ThingsBoard (MQTT)

Sekali saja: di eu.thingsboard.cloud buat device untuk board ini (**Entities → Devices → +**,
mis. nama `ESP32-S3-DAQ02`), salin **access token**-nya, lalu build dengan `$env:TB_TOKEN`.

Setiap update:
1. Naikkan `version` di `Cargo.toml` (mis. `1.0.1`), build **dengan `$env:TB_TOKEN`**.
2. `espflash save-image --chip esp32s3 --flash-size 16mb C:\t\xtensa-esp32s3-espidf\release\enose-kelas-c firmware-c-1.0.1.bin`
3. ThingsBoard → **Advanced features → OTA updates → +**:
   Title **`smart-coffee-enose-kelas-c`** (beda dengan Kelas A!), Version `1.0.1`,
   device profile milik device ini, unggah `.bin`, checksum SHA256.
4. **Entities → Devices → device ini → edit → Firmware** → pilih paket → simpan.

ThingsBoard langsung memberi tahu ESP32 (dorongan atribut), lalu firmware diunduh per potongan
2 KB lewat MQTT (±1–3 menit), hanya saat idle. Status `fw_state` tampil di
**Latest telemetry** device di ThingsBoard dan di field `ota` dashboard Kelas C.
Checksum SHA-256 diverifikasi; bila image baru gagal terhubung, bootloader kembali ke versi lama.

⚠️ Paket dengan Title lain (mis. `smart-coffee-enose` milik Kelas A) **diabaikan** — jangan
assign paket Kelas A/C lewat *device profile* yang dipakai kedua board; assign per device.
Bila Version di ThingsBoard tidak sama dengan `version` di `.bin`, paket itu dilewati (tidak
update berulang) dan `fw_state` = FAILED dengan penjelasan.

## File

| File | Isi |
|---|---|
| `src/main.rs` | Boot, WiFi, NTP, tombol BOOT, serial, thread |
| `src/config.rs` | Semua konfigurasi (WiFi, URL, broker, topik, pemetaan gas) |
| `src/acquisition.rs` | Warm-up, preview live, sesi 500 s, fitur, TinyML, payload telemetri |
| `src/net.rs` | Heartbeat, perintah + ack, kirim hasil (MQTT/HTTP) |
| `src/mqtt.rs` | Klien MQTT (publish hasil, subscribe perintah) |
| `src/ota.rs` | OTA: cek paket, unduh, verifikasi, rollback |
| `src/tb.rs` | Klien MQTT ThingsBoard (atribut firmware, potongan firmware, fw_state) |
| `src/ads1115.rs`, `dht22.rs`, `features.rs`, `ei_model.rs` | Sama dengan firmware Kelas A |
