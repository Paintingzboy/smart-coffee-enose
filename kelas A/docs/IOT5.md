# Monitoring Gas — integrasi tugas IoT 5A & 5C

Proyek menyajikan klasifikasi pola gas UCI D1. Target ESP32-S3 memakai Rust std di ESP-IDF 5.5.3. Training utama tetap Python dan ekspor int8 dengan SHA-256. Gunakan hasil evaluasi GroupKFold per batch pada `hasil/D1/` untuk membahas kinerja D1. Edge Impulse hanya percobaan pembanding; menyamakan manifes dan evaluasi antarlipatan adalah syarat perbandingan angka.

## Peta berkas

| Area | Refactor | Baru |
| --- | --- | --- |
| Dashboard | `frontend/src/App.jsx`, `frontend/index.html` | `frontend/src/gas.css`, `pages/GasPages.jsx`, `pages/GasOta.jsx` |
| Ingestion dan Azure | `backend/contracts/inference-v1.json`, `backend/src/iot5.rs`, `store.rs`, `state.rs`, `migrations/iot5-v1.sql` | Endpoint monitoring, surat mati, status artefak, log kemajuan OTA. Tabel `iot5_device_event` dan `iot5_ingestion` |
| ThingsBoard dan OTA | `backend/src/tb_bridge.rs`, `routes/ota.rs` | `backend/src/ota_campaign.rs` |
| Aplikasi Android | Paket Java lama masih tersedia | `android/gas_gateway/lib/main.dart`, `gateway.dart`, aset UCI dan scaffold Flutter Android |
| Firmware | `firmware/src/d1_ble.rs`, `replay_d1.rs`, `mqtt.rs`, `ota.rs`, `net.rs`, `config.rs` | `firmware/src/inferensi.rs`, `ble.rs`, `ota_slot.rs`, `ota_contract.rs` |
| Laporan | `laporan_otomatis/query/inferensi.sql` tetap dipakai untuk kueri terikat yang terpisah | `query/ringkasan.sql`, `jalankan.sh`, `bangun.py`, `plot.gp`, `laporan.tex` |

## Jalur dan identitas data

1. **BLE.** Paket kompatibel baru menggunakan service `08054a38-0d41-44ef-b709-c75e8b540100`, karakteristik tulis `…0105` dan baca `…0106`. Tiap frame membawa byte 0 untuk mulai/reset, 1 untuk tambah, atau 2 untuk finalisasi dan isi opsional. Request JSON dibatasi 16 KiB. Firmware memvalidasi ID, mode, sintetis dan 416 fitur hingga; balasan berisi label, indeks dan 12 skor skala 1.000.000 yang didekode menjadi probabilitas di HP. Karakteristik `…0101`–`…0104` lama masih disediakan.
2. **Replay.** Flutter punya tiga cuplikan yang diambil dari [UCI D1](https://doi.org/10.24432/C5BG7G), CC BY 4.0. Replay asli menggunakan cuplikan bawaan ESP. Penggeser mengubah fitur Alf tanpa satuan fisik terkalibrasi. Ubah nilai apa pun akan mengaktifkan sintetis.
3. **Live.** Masukan Flutter berupa vektor numerik yang sudah diekstrak dari sensor fisik, dengan urutan 416 fitur identik dengan pipeline D1. Driver ADS1115 lama menghasilkan 8 kanal tegangan dan tidak menyediakan transformasi otomatis ke 416 fitur. Aplikasi tidak mengubah tegangan sesaat menjadi prediksi D1 atau ppm.
4. **Waktu dan identitas.** Timestamp dari gateway dicatat dengan `ts_sync=false`, sehingga server mengambil waktu terimanya. Firmware Wi-Fi menggunakan waktu NTP bila tertandai sinkron. `msg_id` bertahan pada pengiriman ulang antrean; kunci unik Azure ada pada `(device_id, msg_id)`. Untuk BLE, set `IOT5_DEVICE_ID` saat build. Untuk firmware jaringan, set `DEVICE_ID`. Keduanya harus cocok dengan nama ThingsBoard seperti `g01-b01`.
5. **Penerimaan.** Backend membatasi transport HTTP hingga 64 KiB, dengan batas kontrak 4.096 byte. Payload tak sah yang mencapai validator disimpan utuh dalam VARBINARY; V1–V6 terlihat di panel operator. Kueri memakai parameter terikat. Jejak ingestion per jam mulai tersedia setelah migrasi baru diterapkan. Audit penerimaan yang gagal ditulis tercatat di log backend.
6. **Koneksi.** Badge Bluetooth menunjukkan hasil yang baru diterima dari gateway dan menggunakan jendela 120 detik. Heartbeat langsung dan state publikasi perangkat mengatur status daring firmware. LWT retained ada pada jalur broker MQTT logis opsional. Gunakan broker yang mendukung autentikasi TLS dan ACL per alat; jalur ThingsBoard Device API memetakan pesan ke kunci telemetri.

## Konfigurasi dan build

- **Backend.** Set `IOT5_TENANT`, `TB_URL`, `TB_USERNAME` dan `TB_PASSWORD` di environment. `TB_API_KEY` saja tidak cukup untuk langganan WebSocket. Set `DATABASE_*` untuk Azure SQL. Endpoint operator dan perangkat menolak akses bila kuncinya belum diatur.
- **Firmware Windows.** Dari `firmware/`, jalankan `.\build-d1-windows.ps1 -Bluetooth -Offline` untuk BLE. Jalankan tanpa opsi mode untuk Replay serial. Jalankan dengan `-Network` untuk Wi-Fi dan OTA. Set Wi-Fi serta token ThingsBoard di environment; set `IOT5_CONTINUOUS_REPLAY=1` untuk sesi replay berkala setiap 5 detik di firmware jaringan. Rekaman itu merupakan pemutaran berulang, sesuai label replay.
- **Broker MQTT logis.** Konfigurasi opsional `IOT5_MQTT_URL=mqtts://...`, `IOT5_TENANT`, `IOT5_MQTT_USERNAME`, dan `IOT5_MQTT_PASSWORD` memasang publisher langsung untuk jalur `iot5/{tenant}/{device}/...`. Untuk sampai ke backend, integrasikan broker tersebut ke ThingsBoard dengan pemetaan yang sama. Uji ACL broker dan ketahanan sesi diperlukan.
- **Flutter.** Android 12 ke atas. Dari `android/gas_gateway/`, jalankan `flutter pub get`, `flutter analyze`, dan `flutter build apk --debug`. Masukkan access token device di aplikasi. Token tidak disimpan ke antrean. Antrean lokal maksimal 100 pesan dan dihapus per pesan setelah PUBACK. Jika offline, gunakan tombol kirim antrean ketika internet tersedia.
- **OTA.** Firmware jaringan menangani self-test ADC, satu vektor D1 acuan, dan Wi-Fi/MQTT dengan PUBACK sebelum konfirmasi. Kampanye v1.0 memerlukan firmware jaringan, tenant terkonfigurasi, dan versi sasaran yang lebih tinggi. Mulai kampanye hanya untuk biner aplikasi ESP32-S3 yang dibangun dan disiapkan untuk perangkat sasaran.
- **Demo D1 tanpa sensor.** Build jaringan Windows dengan `-Network -ReplayDemo` menjalankan self-test koneksi MQTT dan inferensi D1 acuan. UART wajib siap, sedangkan pemeriksaan ADC berlaku pada build jaringan standar. Uji ini mendemonstrasikan replay dan OTA pada perangkat demo. Gunakan build standar untuk verifikasi ADC. Untuk mengirim cuplikan demo, buka monitor serial pada 115200 baud dengan akhir baris LF, lalu kirim `D1|uci-101`.
- **Hasil serial ke dashboard.** Pada firmware jaringan, `D1_RESULT` berisi hasil model dan `D1_MQTT_ACK` menandai konfirmasi penerimaan MQTT dari ThingsBoard. Bridge meneruskan telemetri `iot5_inference` ke Azure SQL dan dashboard Monitoring. Cuplikan bawaan memakai `mode: replay, synthetic: false`. Input manual lengkap `D1|ID|FITUR` memakai `mode: replay, synthetic: true` karena asal vektornya belum diverifikasi.

## Endpoint yang dipakai dashboard

| Endpoint | Kegunaan |
| --- | --- |
| `GET /api/status` | Status infrastruktur, heartbeat dan gateway Bluetooth |
| `GET /api/iot5/monitor` | Hingga 200 inferensi, ingestion, kanal dan alarm terbaru. Filter `device`, `mode`, `synthetic`, `from` inklusif, `to` eksklusif |
| `GET /api/iot5/dead-letters` | Surat mati beserta muatan utuh, alasan, topik dan versi harapan. Kunci operator wajib. Rentang waktu dan perangkat berlaku; payload rusak belum tentu memiliki mode/sintetis |
| `POST /api/iot5/inference` | Jalur pemeriksaan HTTP dengan `X-Device-Key` dan `X-IoT5-Topic` |
| `POST /api/ota/upload`, `POST /api/ota/assign` | Registri dan penugasan firmware native ThingsBoard |
| `POST /api/iot5/ota/campaign`, `GET /api/iot5/ota/history` | Pengiriman offer/chunk v1.0 lewat RPC, ACK per chunk, log dan progres |
| `GET /api/iot5/report` | Verifikasi PDF terhadap manifes SHA-256 saat `IOT5_REPORT_DIR` tersedia |

## Laporan otomatis

Di lingkungan yang memiliki `sqlcmd` ODBC, `gnuplot` dengan PDF Cairo, Python dengan SciPy, dan `pdflatex`:

```bash
bash laporan_otomatis/jalankan.sh --awal 2026-12-20T00:00:00Z --akhir 2026-12-21T00:00:00Z --mode replay
```

Isi `DATABASE_HOST`, `DATABASE_USER`, `DATABASE_NAME` dan `SQLCMDPASSWORD` melalui environment. Urutannya `SQL → sql.dat → stat.json → .dat → gnuplot → nilai.tex → PDF`. Kueri periode memakai `synthetic = 0`; nilai tanpa flag yang sah tidak masuk statistik. Label di-allowlist, nilai angka dikonversi, dan teks yang masuk LaTeX di-escape. LaTeX selalu memakai `-no-shell-escape`. Manifes mencantumkan hash kueri, data, angka, sumber nilai, dan PDF. Angka ketersediaan memakai durasi interval yang punya catatan state. Hasil uji antarperangkat bersifat eksploratif bila independensi replay belum dibuktikan.

## [PERLU VERIFIKASI]

Verifikasi yang sudah dilakukan: build React dan Rust, widget Flutter, tampilan web 390/1366 px, pengujian HTTP V1–V6 dan deduplikasi pada backend memori, serta simulasi ThingsBoard untuk ACK yang hilang dan pengiriman ulang chunk OTA. Paritas Rust host 100 vektor menghasilkan nol label berbeda. COM10 menjalankan firmware BLE baru. Android menerima hasil `air` dari ESP32 dan menyimpan pesan replay nonsintetis dalam antrean lokal.

- Bekukan dokumen kontrak bersama 5A dan 5C. Isi tenant, ID perangkat, alokasi kuota, dan berita acara.
- Ulangi paritas 100 vektor dan benchmark 1.000 inferensi pada biner final. Bukti papan sebelum refactor tetap ada di `hasil/D1/`.
- Jalankan I2 dengan 30 menit telemetri langsung dari papan. Ulangi deduplikasi, pemulihan, validasi V1–V6, keamanan ACL/TLS dan log event di ThingsBoard serta Azure SQL nyata.
- Verifikasi ekstraksi 416 fitur dan akuisisi live bila perangkat sensor yang sesuai tersedia. Catat validitas kalibrasi serta persediaan label acuan sebelum menyatakan akurasi live atau konsentrasi.
- Lakukan T-OTA-01 sampai T-OTA-07, termasuk kasus image salah, putus unduh, versi turun, pengulangan chunk, self-test gagal, dan boot gagal. Ambil log/ACK, keadaan slot, hash image dan versi teramati. Verifikasi bootloader rollback pada biner produksi. Kampanye RPC yang belum selesai saat proses backend restart memerlukan pengulangan kampanye.
- Jalankan pipeline PDF terhadap periode I2–I4, periksa angka dan SHA-256 pada Azure SQL aktual, serta simpan matriks Lampiran C dan berita acara I1–I6.
- Evaluasi pembanding Edge Impulse dengan manifes yang sepadan. Pemetaan khusus broker lepas menuju ThingsBoard perlu uji pada deployment masing-masing.
