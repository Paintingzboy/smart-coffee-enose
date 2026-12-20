# Matriks Status 5A

## Sudah terbukti
- D1 terkartu dan di-hash.
- Protokol GroupKFold lima batch digunakan; manifes uji dibekukan pada commit 70300a9.
- Garis dasar dan model utama memiliki metrik per lipatan serta matriks kerancuan.
- Bobot int8 diekspor otomatis ke Rust.
- Paritas host 100 vektor menghasilkan nol label berbeda.
- Benchmark ESP32 1000 inferensi menghasilkan median 866 us, p95 884 us, maksimum 897 us.

## Belum terbukti atau terbuka
- Tanggal unduh D1 dan metadata lembar data papan.
- Replay papan dengan catatan peraga yang dapat ditelusuri dari proses akhir.
- Mode live dengan sensor fisik, garis dasar, pemanasan, dan catatan kondisi ruangan.
- MQTT sesuai kontrak IoT5 untuk seluruh topik.
- T-OTA-01 sampai T-OTA-07 dan rollback nyata.
- Hasil integrasi 30 menit I2 serta berita acara lintas kelas.
- Laporan akhir, daftar komponen anggota, dan pernyataan integritas yang ditandatangani.

## Temuan kepatuhan penting
- Kontrak MQTT dan OTA saat ini masih berstatus draf.
- Payload IoT5 di backend baru terpetakan untuk inferensi; topik raw, health, alarm, dan state belum lengkap.
- OTA yang telah ada memakai ThingsBoard, bukan mesin keadaan dan bukti T-OTA sesuai Lampiran B.
- CATATAN.md berisi data sensitif dan telah diabaikan oleh .gitignore, tetapi tidak boleh dimasukkan ke arsip.
