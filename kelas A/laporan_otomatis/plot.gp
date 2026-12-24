set terminal pdfcairo size 15cm,6cm font "sans,10"
set border 3
set key outside
set grid ytics
set xlabel "Jam sejak awal jendela"
set ylabel "Jumlah pesan"
if (show_ingest) {
set output "ingestion.pdf"
plot "ingestion.dat" using 1:2 with linespoints title "Valid" lc rgb "#1b1b1b", \
     "ingestion.dat" using 1:3 with linespoints title "Ditolak" lc rgb "#ce4108", \
     "ingestion.dat" using 1:4 with linespoints title "Duplikat" lc rgb "#777777"
}

set xlabel "Kelatenan ujung ke ujung (ms)"
set ylabel "Proporsi kumulatif"
set yrange [0:1]
if (show_latency) {
set output "latensi.pdf"
plot "latensi.dat" using 1:2 with steps title "Pesan tersinkron" lc rgb "#ce4108"
}
