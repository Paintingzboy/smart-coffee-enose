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

`state/online` menggunakan `status=online` dengan `alasan=boot` atau `reconnect`. Status luring memakai `alasan=shutdown` saat berhenti terkendali atau `will` saat sambungan hilang. Lampirkan `slot_aktif`, `mode`, dan `synthetic`. Setiap perangkat memakai kredensial sendiri. Broker membatasi akses sesuai arah pesan dan menghapus retained state saat perangkat dihentikan permanen.

## Payload inferensi

Skema pelaksana ada di [inference-v1.json](../backend/contracts/inference-v1.json). Draf membatasi payload menjadi 4.096 byte dan `msg_id` menjadi 128 karakter ASCII tercetak tanpa spasi. Pengiriman ulang mempertahankan ID pesan. Timestamp UTC tetap disertakan saat jam belum sinkron. Dengan `ts_sync=false`, penerima menggunakan waktu terima sebagai waktu efektif dan mengecualikan baris dari statistik latensi. Data UCI asli di mode replay memakai `synthetic=false`. Hasil penerbit tiruan memakai `synthetic=true`.

Payload inferensi membedakan klasifikasi dan regresi. Untuk klasifikasi, `label_idx` menunjuk elemen dari `skor` dengan indeks mulai nol. Regresi memakai objek `nilai` per gas dengan satuan `ppm` sesuai dataset berlabel. Untuk kanal fisik, dokumentasikan besaran dan kalibrasi sebelum mengaitkannya dengan konsentrasi.

## Pemetaan ThingsBoard

Perangkat menerbitkan ke `v1/devices/me/telemetry` dengan kunci `iot5_inference`. Nilainya string berisi JSON payload inferensi. Backend memakai **nama device dari ThingsBoard** sebagai identitas pembanding dengan `device_id` di payload. Set `IOT5_TENANT` pada backend untuk mengaktifkan pemetaan. Gunakan nama perangkat ThingsBoard yang sama persis dengan ID di kontrak, misalnya `g01-b01`.

| Subtopik logis | Kunci atau metode ThingsBoard |
| --- | --- |
| `telemetry/inference` | `iot5_inference` |
| `telemetry/raw` | `iot5_raw`; `kanal`, `nilai_adc`, `nilai_satuan=LSB`, resistansi dan lingkungan opsional |
| `telemetry/health` | `iot5_health`; heap, RSSI, reconnect, gagal terbit, alasan reset, slot |
| `event/alarm` | `iot5_alarm`; `jenis`, `tingkat`, `pesan` |
| `state/online` | `iot5_state`; broker MQTT logis memegang retained dan LWT |
| `ota/offer`, `ota/chunk` | RPC `iot5_ota_offer`, `iot5_ota_chunk`, payload dalam `params` |
| `ota/status`, `ota/ack` | `iot5_ota_status`, `iot5_ota_ack` |

Gateway Android mengirim `d1_source=iot5_ble_android` bersama `iot5_inference`. Mode jaringan menerbitkan inferensi replay paling cepat 5 detik sekali dan raw/health sekali tiap 30 detik. Topic logical retained/LWT memakai broker opsional sesuai ACL. Dalam adaptor ThingsBoard, status dan ACK dibaca melalui WebSocket dari kunci telemetri. Penerimaan menghitung V1–V6, deduplikasi V7, dan menandai nilai ADC di luar rentang untuk V8. Jenis alarm yang disiapkan ialah `sensor_putus`, `ota_mandek`, `ambang_terlampaui`, `jaringan`, dan `sistem`. Frekuensi, pilihan alarm dan konfigurasi LWT tetap perlu disepakati saat pembekuan M2.

## Riwayat

| Versi | Status | Perubahan |
| --- | --- | --- |
| 1.0 | Draf | Nama topik, skema inferensi, dan pemetaan ThingsBoard awal. |
