# MONITORING GAS

Sistem IoT 5A & 5C untuk inferensi gas dengan ESP32-S3, dataset UCI D1, Flutter, ThingsBoard, Azure SQL, dan dashboard React. Hasil D1 adalah prediksi kelas pada pola fitur gas. Nilai keyakinan menunjukkan keluaran model untuk satu sampel.

- **Replay** menjalankan cuplikan UCI di ESP32. Perubahan nilai cuplikan di HP ditandai sintetis.
- **Live** menerima 416 fitur hasil ekstraksi sensor yang kompatibel dengan D1. Akuisisi 8 kanal lokal dapat muncul sebagai tegangan mentah. Validasi akurasi live membutuhkan label acuan.
- **Gateway** menerima hasil dari ESP32 lewat BLE dan memublikasikannya ke ThingsBoard lewat MQTT TLS QoS 1.
- **Firmware Wi-Fi** menerbitkan telemetri dari papan dan menangani OTA. Upload melalui ThingsBoard tersedia, begitu juga kampanye v1.0 dengan offer, chunk Base64 dan ACK melalui adaptor RPC.

## Menjalankan lokal

1. Isi `DEVICE_API_KEY` dan `OPERATOR_KEY` pada lingkungan backend lokal untuk uji ingestion dan operasi. Gunakan `backend/.env.example` sebagai daftar variabel. Tanpa konfigurasi Azure, backend menggunakan memori.
2. Jalankan `npm ci` dan `npm run build` dari `frontend/`.
3. Dari `backend/`, jalankan `cargo run --locked`, lalu buka `http://127.0.0.1:3000`.
4. Untuk app Android, jalankan `flutter pub get` dan `flutter build apk --debug` dari `android/gas_gateway/`.

[Peta perubahan, konfigurasi, dan daftar verifikasi](docs/IOT5.md) · [Kontrak MQTT](kontrak/kontrak_mqtt_v1.0.md) · [Kontrak OTA](kontrak/kontrak_ota_v1.0.md) · [Pelatihan dan uji D1](training/d1/README.md)
