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

Alur OTA CoffeeSense yang ada masih memakai protokol ThingsBoard. Untuk memenuhi draf ini, implementasi lintas kelas perlu menyepakati broker dan jalur distribusi, lalu menjalankan T-OTA-01 sampai T-OTA-07 dengan log transisi dan versi firmware yang teramati.

| Versi | Status | Perubahan |
| --- | --- | --- |
| 1.0 | Draf | Muatan, transisi, dan pemeriksaan OTA diturunkan dari Lampiran B. |
