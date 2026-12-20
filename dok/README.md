# Draf laporan 5A

## Kompilasi

Perangkat kompilasi LaTeX/gnuplot belum terpasang pada lingkungan ini.
Setelah gnuplot dan distribusi TeX tersedia, jalankan dari root repositori:

```powershell
gnuplot dok/gnuplot/skor_per_lipatan.gp
gnuplot dok/gnuplot/waktu_inferensi.gp
Set-Location dok
pdflatex -interaction=nonstopmode -no-shell-escape laporan.tex
pdflatex -interaction=nonstopmode -no-shell-escape laporan.tex
```

## Isi

- `laporan.tex`: draf laporan 5A/P1 yang hanya memakai angka dari artefak hasil.
- `MATRIKS_5A.md`: ringkasan bukti dan pekerjaan terbuka.
- `dat/`: data sumber grafik.
- `gnuplot/`: skrip grafik.
- `gbr/`: keluaran grafik PDF setelah gnuplot dijalankan.
