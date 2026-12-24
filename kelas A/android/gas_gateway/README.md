# Monitoring Gas Gateway

Aplikasi Flutter untuk Android 12+. Gunakan firmware `d1-ble` yang menyediakan UUID upload 0105 dan UUID hasil 0106, lalu pilih target ESP32 lewat tombol **Cari ESP32**.

- Replay asli mengirim ID cuplikan UCI. Ubah fitur lewat penggeser untuk membuat replay sintetis.
- Live menerima vektor 416 fitur dari akuisisi yang kompatibel dengan D1. Masukan dinilai di perangkat. Skor prediksi tidak mengukur akurasi live.
- Access token ThingsBoard EU hanya ada di memori. Pakai token device yang namanya sama dengan `IOT5_DEVICE_ID` pada ESP32. Publikasi QoS 1 mengikuti balasan BLE; tombol kirim antrean dapat dipakai setelah internet pulih.

```powershell
flutter pub get
flutter build apk --debug
adb install -r build/app/outputs/flutter-apk/app-debug.apk
```

Aset sampel dari UCI Gas Sensor Array Under Flow Modulation, DOI `10.24432/C5BG7G`, CC BY 4.0. Lihat [peta integrasi](../../docs/IOT5.md).
