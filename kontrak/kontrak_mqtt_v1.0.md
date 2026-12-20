# Draf kontrak MQTT IoT5 v1.0

Rujukan penugasan ?9 dan Lampiran A. Status: draf untuk dibahas dan dibekukan bersama 5A?5C pada M2. Keputusan yang masih terbuka mencakup tenant, nama papan, kuota publikasi, jenis alarm, dan penanggung jawab persetujuan.

## Topik dan arah pesan

Ruang nama logis: `iot5/{tenant}/{device_id}/{kategori}/{subtopik}`. Gunakan tenant dan device ID huruf kecil ASCII, angka, dan tanda hubung. ID perangkat harus unik lintas tenant karena kunci penerimaan adalah pasangan `(device_id, msg_id)`.

| Subtopik logis | Pengirim | QoS | Retained |
| --- | --- | --- | --- |
| `telemetry/inference` | 5A | 1 | Tidak |
| `telemetry/raw` | 5A | 0 | Tidak |
| `telemetry/health` | 5A | 1 | Tidak |
| `event/alarm` | 5A | 1 | Tidak |
| `state/online` | 5A dan broker untuk LWT | 1 | Ya |
| `ota/status`, `ota/ack` | 5A | 1 | Tidak |
| `ota/offer`, `ota/chunk` | 5C | 1 | Tidak |

`state/online` menggunakan status `online` atau `offline`. Status luring memakai alasan `shutdown` saat berhenti terkendali atau `will` saat sambungan hilang. Setiap perangkat memakai kredensial sendiri dan broker membatasi akses sesuai arah pesan.

## Payload inferensi

Skema pelaksana ada di [inference-v1.json](../backend/contracts/inference-v1.json). Draf membatasi payload menjadi 4.096 byte dan `msg_id` menjadi 128 karakter ASCII tercetak tanpa spasi. Pengiriman ulang mempertahankan ID pesan. Timestamp UTC tetap disertakan saat jam belum sinkron. Dengan `ts_sync=false`, penerima menggunakan waktu terima sebagai waktu efektif dan mengecualikan baris dari statistik latensi. Data UCI asli di mode replay memakai `synthetic=false`. Hasil penerbit tiruan memakai `synthetic=true`.

Payload inferensi membedakan klasifikasi dan regresi. Untuk klasifikasi, `label_idx` menunjuk elemen dari `skor` dengan indeks mulai nol. Regresi memakai objek `nilai` per gas dengan satuan `ppm` sesuai dataset berlabel. Untuk kanal fisik, dokumentasikan besaran dan kalibrasi sebelum mengaitkannya dengan konsentrasi.

## Pemetaan ThingsBoard

Perangkat menerbitkan ke `v1/devices/me/telemetry` dengan kunci `iot5_inference`. Nilainya string berisi JSON payload inferensi. Backend memakai **nama device dari ThingsBoard** sebagai identitas pembanding dengan `device_id` di payload. Set `IOT5_TENANT` pada backend untuk mengaktifkan pemetaan. Gunakan nama perangkat ThingsBoard yang sama persis dengan ID di kontrak, misalnya `g01-b01`.

Versi ini mengimplementasikan pemetaan untuk inferensi. Pemetaan paket raw, health, alarm, status perangkat, serta protokol OTA perlu disepakati dan diuji. Pemetaan ThingsBoard harus dicantumkan dalam lampiran laporan.

## Riwayat

| Versi | Status | Perubahan |
| --- | --- | --- |
| 1.0 | Draf | Nama topik, skema inferensi, dan pemetaan ThingsBoard awal. |
