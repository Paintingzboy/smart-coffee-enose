set terminal pdfcairo enhanced font "Helvetica,10" size 12cm,8cm
set output "dok/gbr/waktu_inferensi.pdf"
set xlabel "Pengulangan"
set ylabel "Waktu inferensi ({/Symbol m}s)"
set grid ytics
plot "dok/dat/waktu_inferensi.dat" using 1:2 with lines title "Inferensi"
