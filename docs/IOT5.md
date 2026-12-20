# Integrasi penugasan IoT 5A?5C

Pekerjaan ini menggunakan backend di root repo. Draf kontrak berada di [kontrak MQTT](../kontrak/kontrak_mqtt_v1.0.md) dan [kontrak OTA](../kontrak/kontrak_ota_v1.0.md).

## Coba lokal

Jalankan backend tanpa variabel Azure SQL untuk memakai penyimpanan memori. Bila ada konfigurasi Cargo global untuk folder build, arahkan `CARGO_TARGET_DIR` ke direktori yang dapat ditulis.

```powershell
cargo run --locked --manifest-path backend/Cargo.toml
```

Di terminal kedua, dari root repo:

```powershell
python tools/test_iot5_ingestion.py
```

Skrip memakai endpoint `POST /api/iot5/inference` dengan `X-Device-Key` dan `X-IoT5-Topic`. Gunakan hanya server uji. Seluruh inferensi contoh ditandai sintetis. Skrip menguji pengiriman serentak dengan ID sama, satu payload regresi, tujuh penolakan, dan jumlah baris penyimpanan melalui `GET /api/iot5/status` yang memerlukan `X-Operator-Key`.

Hasil uji lokal melalui HTTP dengan penyimpanan memori: dari 12 pesan sintetis, 2 baris inferensi tersimpan, 3 pesan terhitung sebagai duplikat, 7 muatan ditolak dan tercatat sebagai surat mati, dan tidak ada kegagalan penyimpanan. Setelah migrasi Azure SQL diterapkan, jalankan kembali pengujian pada database uji untuk membuktikan perilaku penyimpanan SQL.

Batas kontrak 4.096 byte. Jalur HTTP uji menyimpan muatan yang melampaui batas itu secara utuh hingga batas transport 64 KiB. Di atas 64 KiB, Axum menolak permintaan sebelum layanan ingestion menerima payload. Penghitung penerimaan berlaku per proses. Jumlah baris tersimpan berasal dari penyimpanan yang sedang dipakai.

## Azure SQL dan ThingsBoard

Backend menjalankan [migrasi IoT5](../backend/migrations/iot5-v1.sql) saat startup di mode Azure SQL. Data inferensi dan surat mati masuk ke tabel terpisah. Indeks menyediakan pencarian per perangkat dan waktu, serta jendela laporan data nonsintetis. Untuk menjalankan jalur MQTT, atur `IOT5_TENANT` dan gunakan nama perangkat yang sesuai draf kontrak. Setiap hasil inferensi dikirim sebagai satu pesan; ThingsBoard menyimpan nilai per perangkat, kunci, dan timestamp, sehingga pesan berbeda pada kunci dan timestamp broker yang sama dapat tergabung sebelum diterima backend. Uji putus-sambung melalui MQTT dan Azure SQL masih diperlukan.

[Kueri awal](../laporan_otomatis/query/inferensi.sql) menerima periode UTC dan mode, menyaring data sintetis, dan menghasilkan distribusi inferensi serta ringkasan latensi tersinkron. Latensi pada hasil ini diukur hingga backend menerima muatan, sehingga penundaan saat pemulihan riwayat dapat ikut terukur.

## Bagian yang masih terbuka

- Pembekuan kontrak bersama, pemilihan satu tugas UCI oleh kelompok 5A, dan bukti pelatihan, ekspor model, inferensi ESP32, replay, serta sesi live.
- Publikasi IoT5 dari firmware, skema dan ingestion untuk raw/health/alarm/state, serta indikator tiga status perangkat dan kesehatan ingestion di dashboard.
- Kampanye OTA sesuai kontrak, registri riwayat lengkap, uji mandiri setelah boot, dan pengujian rollback nyata.
- Verifikasi migrasi dan kueri di Azure SQL, serta uji penerimaan QoS 1 dengan broker dan papan.
- Statistik lainnya, grafik gnuplot, templat dan pembangkit PDF LaTeX, bukti Lampiran C, berita acara integrasi, dan arsip penyerahan akhir.
