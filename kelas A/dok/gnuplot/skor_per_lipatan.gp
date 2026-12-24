set terminal pdfcairo enhanced font "Helvetica,10" size 12cm,8cm
set output "dok/gbr/skor_per_lipatan.pdf"
set xlabel "Lipatan validasi silang"
set ylabel "Skor (0-1)"
set yrange [0:1]
set grid ytics
set style data linespoints
plot "dok/dat/skor_per_lipatan.dat" using 1:2 with linespoints pt 7 title "Macro-F1", \
     "" using 1:3 with linespoints pt 5 title "Balanced accuracy"
