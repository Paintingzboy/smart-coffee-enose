# Baseline P1/D1

Jalankan perintah dari root repositori. Simpan ZIP dan kedua berkas ekstraksi
di bawah data/D1/. Versi lingkungan yang dipakai tercatat di
[lingkungan.txt](../../hasil/D1/lingkungan.txt).

## Persiapan pertama

```powershell
python training/d1/siapkan.py --tanggal-unduh YYYY-MM-DD
```

Isi tanggal unduh aktual. Jika sudah ada manifes, skrip mempertahankan
pembagiannya. Tanggal unduh pada [kartu data](../../data/D1/kartu_data_D1.md)
dapat dilengkapi langsung jika awalnya belum diketahui. Hash dataset ada di
[checksums.sha256](../../data/D1/checksums.sha256).

## Ulangi evaluasi awal

```powershell
python training/d1/train_baseline.py
```

Baseline regresi logistik memakai parameter tetap C=1, solver lbfgs, dan seed
20262027. Penskalaan dilatih ulang di dalam setiap lipatan. Tidak ada augmentasi
atau pemilihan fitur berdasarkan label. Fitur amplitudo frekuensi rendah dan
tinggi dibatasi ke 13 siklus pertama. Macro-F1 dan balanced accuracy memakai
kelas yang muncul di sisi uji pada masing-masing lipatan. Matriks kerancuan
tetap mencakup seluruh 12 kelas, termasuk air, dan prediksi uji hanya diambil
satu kali untuk setiap eksperimen.

- [Manifes lipatan dan hash](../../hasil/D1/manifes_uji.json)
- [Metrik tiap lipatan](../../hasil/D1/skor_per_lipatan.csv)
- [Metrik per kelas, kelas yang absen, dan ringkasan](../../hasil/D1/metrik_baseline.json)
- [Matriks kerancuan penuh](../../hasil/D1/matriks_kerancuan.csv)
- [Prediksi per eksperimen](../../hasil/D1/prediksi_baseline.csv)

Sebelum tuning, catat manifes dan hash-nya dalam commit tersendiri sesuai
panduan ?6.4. Lingkar dalam untuk tuning juga harus dibagi berdasarkan batch
dengan memakai data latih dari lipatan luar saja. Model terkuantisasi, ekspor
Rust, dan pengukuran pada ESP32 masih terbuka.

## Model utama dan ekspor Rust

Setelah manifes dan hash tercatat dalam commit pembekuan:

```powershell
python training/d1/train_model.py
python training/d1/export_rust.py
```

Model utama menggunakan StandardScaler, PCA, dan regresi logistik. Pemilihan
dimensi PCA dan C dijalankan di lingkar dalam GroupKFold. Metrik di
[metrik_model.json](../../hasil/D1/metrik_model.json) berasal dari lima batch
uji luar. Matrik kerancuan [Python](../../hasil/D1/matriks_model_python.csv)
dan [int8](../../hasil/D1/matriks_model_int8.csv) berisi prediksi luar.
Model yang diekspor dilatih ulang untuk deployment dengan seluruh D1.

Ekspor menggabungkan proyeksi PCA dan koefisien regresi menjadi satu operasi
linier. Bobot dikompresi ke int8 dengan skala per kelas. Normalisasi, bias,
dan akumulasi memakai f32. Parameter numerik memerlukan 8.416 byte. Anggaran
desain sementara adalah 12 KiB untuk parameter numerik dan 4 KiB untuk buffer
numerik. Anggaran ini belum merupakan hasil pengukuran stack atau flash di
papan. Sumber model Rust dibangkitkan dari artefak JSON dan memuat hash-nya.

## Paritas Python dan Rust

```powershell
New-Item -ItemType Directory -Force firmware/target | Out-Null
rustc --edition 2021 -O training/d1/replay_host.rs -o firmware/target/d1-replay-host.exe
python training/d1/check_replay.py --host firmware/target/d1-replay-host.exe
```

[Vektor acuan](../../hasil/D1/vektor_acuan.csv) terdiri dari 58 rekaman UCI
dan 42 kasus batas sintetis. Rekaman UCI digunakan kembali setelah fit
deployment untuk memeriksa kesamaan komputasi. Bukti akurasi model tetap
berasal dari lipatan uji luar. Ambang paritas ditetapkan pada selisih skor
maksimum 1e-4 dengan nol label berbeda.

Uji Rust host mencakup 100 vektor, dengan selisih skor maksimum sekitar
1,20e-7 dan nol label berbeda. Hasil per vektor ada pada
[paritas_host.csv](../../hasil/D1/paritas_host.csv).

Di Windows, jalankan `./build-d1-windows.ps1` dari folder `firmware/`.
Skrip menghasilkan ELF di `C:\t\xtensa-esp32s3-espidf\release\teknologi-io-t-a`
dan meneruskan argumen GCC dengan response file untuk mengatasi error linker
206. Pakai `-Offline` jika paket dan toolchain sudah ada di cache lokal.
Untuk Linux, jalankan `cargo build --release --locked --features d1_replay_only`.
Mode ini membuka jalur replay serial sebelum inisialisasi Wi-Fi dan sensor.

Untuk replay otomatis, instal pyserial jika belum tersedia dan jalankan
`python training/d1/check_replay.py --port COM3` dengan mengganti COM3 sesuai
port papan. Tutup monitor serial lain sebelum menjalankannya. Skrip menyimpan
log serial dan perbandingan dengan acuan.

Untuk replay manual, kirim perintah dalam
[replay_d1.txt](../../hasil/D1/replay_d1.txt) lewat serial, satu baris per
pesan, dan tunggu baris D1_RESULT sebelum mengirim baris berikutnya. Simpan
tangkapan keluaran serial sebagai berkas teks. Lalu jalankan:

```powershell
python training/d1/check_replay.py --log-papan jalur/log-esp32.txt
```

D1 memakai 416 fitur UCI yang sudah diekstrak. Perintah serial menjalankan
model pada fitur tersebut. Jalur akuisisi kopi delapan kanal mengikuti
alur CoffeeSense. Publikasi hasil replay dengan kontrak IoT5 dan pengujian OTA
masih terbuka.

## Pengukuran waktu inferensi di ESP32

Gunakan firmware replay yang sudah terpasang. Tutup monitor serial, cek port
dengan `python -m serial.tools.list_ports`, lalu jalankan dari root repo:

```powershell
python training/d1/benchmark_papan.py --port COM8 --clock-mhz 160
```

Sesuaikan COM dengan port aktual dan angka frekuensi dengan baris `cpu freq`
pada log boot ESP32. Skrip menjalankan 10 pemanasan lalu 1.000 inferensi,
memakai 58 rekaman UCI secara bergiliran. Pengiriman lewat USB membutuhkan
beberapa menit. Timer berjalan di firmware dan hanya mengukur fungsi
inferensi, termasuk normalisasi dan softmax. Keluaran `waktu_inferensi.csv`,
`ringkasan.json`, dan `serial.log` tersimpan di `hasil/D1/benchmark_papan/`.
Skrip hanya membuat ringkasan bila seluruh respons berasal dari model yang
sesuai dan labelnya cocok dengan acuan.

## Demo D1 lewat USB tanpa HP

Flash firmware D1 Replay (`d1_replay_only`), colokkan ESP32 ke laptop dengan
kabel USB data, lalu tutup monitor serial. Dari root proyek, jalankan:

```powershell
python training/d1/demo_usb.py --port COM10
```

Ganti `COM10` sesuai port papan. Skrip mengirim tiga sampel UCI ke ESP32 dan
menampilkan kelas serta waktu inferensi yang dikembalikan papan.

Jika ingin meneruskan hasil ke ThingsBoard Cloud EU lewat internet laptop,
pasang `paho-mqtt` versi 2 dan tambahkan `--mqtt`. Masukkan access token
perangkat uji saat diminta. Laptop menerbitkan hasil D1 melalui MQTT dengan
`d1_source=uci_replay_usb_laptop`. Lihat hasilnya di **Latest telemetry**.

## Demo D1 lewat access point ESP32

Dari folder `firmware/`, isi `COFFEESENSE_AP_PASS` dengan kata sandi demo
pilihanmu (8–63 karakter ASCII), lalu jalankan:

```powershell
.\build-d1-windows.ps1 -AccessPoint -Offline
```

Flash ELF `d1-access-point` yang dicetak skrip. Sambungkan HP ke Wi-Fi
`CoffeeSense-D1`, lalu buka alamat HTTP yang dicetak di monitor serial.
Pilih salah satu rekaman UCI yang disediakan untuk melihat prediksi dan waktu
inferensi. Tiga vektor demo dari D1 (DOI `10.24432/C5BG7G`, CC BY 4.0)
adalah `uci-100`, `uci-101`, dan `uci-108` dari `vektor_acuan.csv`.
Mode ini melayani HP secara lokal. Pengiriman MQTT dan dashboard Railway
memerlukan jalur internet tersendiri.

## Demo Bluetooth dan relay MQTT Android

Build ELF `d1-ble` dari direktori `firmware/` dengan
`.\build-d1-windows.ps1 -Bluetooth -Offline`. Firmware menyediakan perangkat
BLE `D1-BLE` dengan satu karakteristik perintah dan tiga karakteristik hasil D1.
Aplikasi Android ada di
`android/d1-relay/` dan dibangun dengan `gradle assembleDebug`.

Pada Android, aktifkan Bluetooth dan data seluler, buka **CoffeeSense D1
Relay**, beri izin perangkat sekitar, pilih **Cari ESP32 D1-BLE**, lalu pilih
salah satu tombol data dummy. HP mengirim ID `uci-100`, `uci-101`, atau
`uci-108` ke ESP32 melalui BLE. ESP32 mengambil fitur D1 yang ditanam,
menjalankan inferensi, memperbarui karakteristik hasil, dan mengirim hasil kembali
ke HP.

Masukkan access token **perangkat uji** ThingsBoard Cloud EU. Setelah ESP32
mengembalikan hasil, aplikasi otomatis meneruskan hasil lewat MQTT; tombol
**Kirim MQTT** tersedia sebagai kirim ulang. Periksa **Latest telemetry** dan
halaman dashboard. Keluaran memakai `d1_sample_id`, `d1_label`,
`d1_inference_us`, dan `d1_source=uci_replay_ble_phone_to_esp`.

Jalur BLE ini adalah cadangan demo. Untuk bukti integrasi sesuai tugas,
gunakan pengiriman MQTT dari firmware dan jalankan uji OTA dengan Wi-Fi
sebagaimana Lampiran B.4.
