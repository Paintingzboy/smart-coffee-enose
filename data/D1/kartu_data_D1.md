# Kartu data D1 ? Gas Sensor Array Under Flow Modulation

- Sumber: UCI Machine Learning Repository, DOI [10.24432/C5BG7G](https://doi.org/10.24432/C5BG7G).
- Donatur: Andrey Ziyatdinov dan Jordi Fonollosa. Lisensi: CC BY 4.0.
- Tanggal unduh: belum dikonfirmasi.
- Artikel asal: Ziyatdinov dkk., *Bioinspired early detection through gas flow
  modulation in chemo-sensory systems*, Sensors and Actuators B: Chemical, 2015.
- SHA-256 arsip dan kedua berkas ekstraksi: [checksums.sha256](checksums.sha256).
  Kedua berkas ekstraksi cocok dengan isi ZIP.
- Hitungan lokal: 58 eksperimen unik di features.csv, 12 kelas,
  5 batch, dan 928 baris sensor ? sampel di rawdata.csv.gz
  (16 kanal untuk masing-masing dari 58 sampel, 7.500 titik per baris).
- Features.csv dan rawdata.csv.gz merepresentasikan sampel yang sama pada
  granularitas berbeda. Hitungan 58 eksperimen sesuai metadata UCI.
- Masukan P1: 416 amplitudo Alf dan Ahf dari siklus 1?13. Kolom
  S*_max dan metadata dikecualikan. Label adalah lab, grup adalah batch,
  dan ID eksperimen adalah exp. Semua fitur yang dipilih bernilai hingga.

| Batch | Sampel |
| --- | ---: |
| day-1-morning | 19 |
| day-2-afternoon | 10 |
| day-2-morning | 10 |
| day-3-morning | 11 |
| day-4-afternoon | 8 |

| Kelas | Sampel |
| --- | ---: |
| ace-0.1 | 6 |
| ace-0.1-eth-0.1 | 4 |
| ace-0.1-eth-0.3 | 5 |
| ace-0.1-eth-1 | 3 |
| ace-0.3 | 6 |
| ace-0.3-eth-0.1 | 5 |
| ace-1 | 3 |
| ace-1-eth-0.1 | 3 |
| air | 8 |
| eth-0.1 | 6 |
| eth-0.3 | 4 |
| eth-1 | 5 |
