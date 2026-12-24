# Draf kontrak OTA IoT5 v1.0

Rujukan penugasan ?10 dan Lampiran B. Status: draf untuk disepakati oleh 5A dan 5C sebelum M2. Ukuran potongan, laju kirim, tenggat, dan konfigurasi broker masih memerlukan kesepakatan.

| Pesan | Pengirim | Muatan minimum |
| --- | --- | --- |
| `ota/offer` | 5C | `schema_version`, `campaign_id`, `device_id`, `ts`, `fw_version`, `fw_version_code`, `fw_sha256`, `fw_size_byte`, `chunk_size_byte`, `chunk_count`, `chunk_encoding`, `min_fw_version_code`, `allow_downgrade`, `timeout_unduh_s`, `timeout_self_test_s` |
| `ota/chunk` | 5C | `schema_version`, `campaign_id`, `device_id`, `seq`, `total`, `data` (base64), `chunk_sha256` |
| `ota/ack` | 5A | `campaign_id`, `seq`, `diterima`, `chunk_hash_cocok` |
| `ota/status` | 5A | `schema_version`, `device_id`, `msg_id`, `ts`, `ts_sync`, `uptime_ms`, `campaign_id`, `state`, `state_sebelumnya`, `alasan`, `chunk_diterima`, `chunk_total`, `fw_version_berjalan`, `fw_version_sasaran`, `slot_aktif`, `slot_sasaran` |

Semua pesan memakai QoS 1. Server OTA memegang hak publikasi `ota/offer` dan `ota/chunk`. Perangkat memeriksa versi monoton, ukuran slot pasif, jumlah potongan dan SHA-256 potongan serta biner. Offset penulisan berasal dari `seq ? chunk_size_byte` agar penulisan ulang potongan idempoten. Validasi hash biner selesai sebelum slot dipilih untuk boot berikutnya.

Urutan normal: `IDLE ? OFFERED ? DOWNLOADING ? VERIFYING ? READY_TO_BOOT ? REBOOTING ? SELF_TEST ? CONFIRMED`. Gunakan `FAILED` untuk kegagalan sebelum boot dan `ROLLED_BACK` untuk kegagalan setelah boot. Uji mandiri mencakup ADC, inferensi vektor acuan, dan publikasi MQTT. Registri menyimpan metadata paket dan riwayat kampanye, termasuk kegagalan.

Implementasi v1.0 mengirim `ota/offer` dan `ota/chunk` sebagai RPC ThingsBoard `iot5_ota_offer` dan `iot5_ota_chunk`. Biner memakai chunk 2.048 byte (potongan akhir dapat lebih pendek), Base64, SHA-256 per chunk dan SHA-256 keseluruhan. Backend menunggu satu `iot5_ota_ack` per `seq` dan mengulang paling banyak tiga kali dengan ID serta isi potongan tetap. Draf kode versi adalah `major*1000000+minor*1000+patch`. Papan melaporkan `iot5_ota_status`. Tenggat unduh server 600 detik dan uji boot 75 detik sejak thread jaringan mulai. Firmware menolak downgrade dalam mode kampanye normal.

Backend persisten menyimpan riwayat status. Sesi pengiriman biner berjalan di memori dan satu transfer aktif per perangkat. Jika proses backend berhenti, kampanye ditandai mandek lewat waktu status dan perlu diulang. Jalur registri native ThingsBoard juga tetap tersedia untuk firmware yang mengunduh paket melalui HTTPS. Uji T-OTA-01 sampai T-OTA-07 pada papan aktual tetap perlu dijalankan dan dicatat.

| Versi | Status | Perubahan |
| --- | --- | --- |
| 1.0 | Draf | Muatan, transisi, dan pemeriksaan OTA diturunkan dari Lampiran B. |
