# Monitoring Gas

Proyek Teknologi IoT 5A dan 5C. ESP32-S3 menjalankan model klasifikasi gas UCI D1 dan dashboard menampilkan hasil inferensinya.

- [kelas A](kelas%20A/) memuat firmware ESP32-S3, pelatihan Python, gateway Android, backend, dan dashboard Monitoring Gas.
- [kelas C](kelas%20C/) memuat backend CoffeeSense, aset dashboard yang tersedia, dan firmware DAQ02.
- [Laporan akhir Kelas 5A Kelompok 4](kelas%20A/laporan_akhir/laporan.pdf) mencatat model D1 dan pengujian integrasi.

## Cetak hasil analisis

Di dashboard **Monitoring**, tekan **Cetak hasil** pada kartu hasil inferensi. Untuk mencetak hasil sebelumnya, buka **Database Azure** dan pilih tombol **Cetak hasil** pada baris yang diinginkan. Pilih printer atau **Simpan sebagai PDF** di dialog browser.

Petunjuk build dan konfigurasi ada di [README kelas A](kelas%20A/README.md) dan [README firmware kelas C](kelas%20C/firmware-kelas-c/README.md). Dockerfile di akar repo membangun aplikasi Monitoring Gas dari folder kelas A.
