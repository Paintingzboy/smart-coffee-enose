"""Bangun laporan model D1 (LaTeX + gnuplot) hanya dari berkas di hasil/D1. Tidak ada angka ketik tangan."""
import csv, hashlib, json, shutil, subprocess, sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent
SRC = ROOT.parent / "hasil" / "D1"
OUT = ROOT / "build"
ESC = {"\\": r"\textbackslash{}", "{": r"\{", "}": r"\}", "$": r"\$", "&": r"\&", "#": r"\#", "_": r"\_", "%": r"\%"}


def tex(x):
    return "".join(ESC.get(c, c) for c in str(x))


def sha(p):
    return hashlib.sha256(Path(p).read_bytes()).hexdigest()


def tabel(head, rows, spec=None):
    spec = "|" + "|".join(spec or "l" * len(head)) + "|"
    return ("\\begin{tabular}{" + spec + "}\n\\hline\n\\rowcolor{hdr} " + " & ".join(f"\\textbf{{{tex(h)}}}" for h in head) + " \\\\\n\\hline\n" +
            "\n".join(" & ".join(map(tex, r)) + " \\\\ \\hline" for r in rows) + "\n\\end{tabular}")


def main():
    OUT.mkdir(exist_ok=True)
    model = json.loads((SRC / "metrik_model.json").read_text(encoding="utf-8"))
    base = json.loads((SRC / "metrik_baseline.json").read_text(encoding="utf-8"))
    bench = json.loads(next((SRC / "benchmark_papan").glob("*/ringkasan.json")).read_text(encoding="utf-8"))
    parity = list(csv.DictReader((SRC / "paritas_host.csv").open(encoding="utf-8")))
    board_par = list(csv.DictReader((SRC / "paritas_papan.csv").open(encoding="utf-8")))
    cm = list(csv.reader((SRC / "matriks_model_int8.csv").open(encoding="utf-8")))
    classes = cm[0][1:]
    mat = [[int(v) for v in r[1:]] for r in cm[1:]]

    # --- data gnuplot ---
    bf = {f["batch_uji"]: f for f in base["lipatan"]}
    with (OUT / "lipatan.dat").open("w", encoding="ascii") as f:
        f.write("# idx batch f1_baseline f1_pca_lr_int8\n")
        for i, fold in enumerate(model["lipatan"]):
            b = fold["batch_uji"]
            f.write(f"{i} {b} {bf[b]['macro_f1']:.6f} {fold['int8']['macro_f1']:.6f}\n")
    with (OUT / "kerancuan.dat").open("w", encoding="ascii") as f:
        for i, row in enumerate(mat):
            tot = sum(row) or 1
            for j, v in enumerate(row):
                f.write(f"{j} {i} {v / tot:.6f}\n")
            f.write("\n")
    labels = ",".join(f'"{c}" {i}' for i, c in enumerate(classes))
    (OUT / "plot.gp").write_text(f'''set terminal pdfcairo size 15cm,7cm font "sans,9"
set border 3
set grid ytics
set key outside
set style data histogram
set style histogram cluster gap 1
set style fill solid 0.85 border -1
set boxwidth 0.9
set yrange [0:1.05]
set ylabel "Macro-F1"
set xlabel "Batch uji (GroupKFold)"
set output "lipatan.pdf"
plot "lipatan.dat" using 3:xtic(2) title "Baseline" lc rgb "#777777", \\
     "" using 4 title "PCA+LR int8" lc rgb "#ce4108"
unset style histogram
set style data lines
set terminal pdfcairo size 12cm,10cm font "sans,8"
set output "kerancuan.pdf"
unset grid
set border 31
set xlabel "Kelas prediksi"
set ylabel "Kelas aktual"
set xtics rotate by -45 ({labels})
set ytics ({labels})
set cbrange [0:1]
set palette defined (0 "white", 1 "#ce4108")
set yrange [11.5:-0.5]
set xrange [-0.5:11.5]
set key off
plot "kerancuan.dat" using 1:2:3 with image
''', encoding="utf-8")

    # --- angka ringkas dari berkas ---
    rm, rb = model["ringkasan"]["int8"], base["ringkasan"]
    diff_host = sum(r["label_acuan"] != r["label_rust"] for r in parity)
    diff_board = sum(r["label_acuan"] != r["label_rust"] for r in board_par)
    max_gap = max(float(r["selisih_maks"]) for r in parity)
    pm = lambda d: f"{d['rata_rata']:.4f} $\\pm$ {d['sd_lipatan']:.4f}"
    cv = tabel(("Metrik", "Baseline", "PCA + LR int8 (dipasang)"),
               [("Macro-F1", pm(rb["macro_f1"]), pm(rm["macro_f1"])),
                ("Balanced accuracy", pm(rb["balanced_accuracy"]), pm(rm["balanced_accuracy"])),
                ("Akurasi", pm(rb["akurasi"]), pm(rm["akurasi"]))], "lll").replace("\\$\\textbackslash{}pm\\$", "$\\pm$")
    # sel berisi $\pm$ sudah aman: bangun ulang tanpa escape pada sel itu
    rows = [("Macro-F1", rb["macro_f1"], rm["macro_f1"]), ("Balanced accuracy", rb["balanced_accuracy"], rm["balanced_accuracy"]),
            ("Akurasi", rb["akurasi"], rm["akurasi"])]
    cv = ("\\begin{tabular}{|l|l|l|}\n\\hline\n\\rowcolor{hdr} \\textbf{Metrik} & \\textbf{Baseline} & \\textbf{PCA + LR int8 (dipasang)} \\\\\n\\hline\n" +
          "\n".join(f"{n} & {pm(a)} & {pm(b)} \\\\ \\hline" for n, a, b in rows) + "\n\\end{tabular}")
    dep = model["deployment"]
    hw = tabel(("Besaran", "Nilai"), [
        ("Median latensi inferensi (mikrodetik)", f"{bench['median_us']:.0f}"), ("P95 (mikrodetik)", bench["p95_us"]),
        ("Maksimum (mikrodetik)", bench["maximum_us"]), ("Jumlah inferensi", bench["jumlah_inferensi"]),
        ("Pemanasan", bench["pemanasan"]), ("CPU (MHz, dari log boot)", bench["cpu_mhz_dari_log_boot"]),
        ("Parameter model (byte)", f"{model['parameter_bytes']} dari {model['anggaran_parameter_bytes']}")], "ll")
    macros = {
        "ManifestCommit": tex(model["commit_manifes"]), "ManifestSha": tex(model["manifes_sha256"]),
        "ModelSha": tex(bench["model_sha256"]), "CVTable": cv, "HWTable": hw,
        "Deploy": tex(f"PCA {dep['pca__n_components']} komponen, C={dep['logisticregression__C']}"),
        "ParityHost": tex(f"{len(parity)} vektor, {diff_host} selisih label, selisih skor maksimum {max_gap:.2e} (ambang {model['ambang_paritas_host']})"),
        "ParityBoard": tex(f"{len(board_par)} vektor, {diff_board} selisih label terhadap acuan"),
        "BenchCache": tex(bench["kondisi_cache"]), "BenchScope": tex(bench["cakupan"]),
    }
    (OUT / "nilai.tex").write_text("".join(f"\\newcommand{{\\M{k}}}{{{v}}}\n" for k, v in macros.items()), encoding="utf-8")
    shutil.copyfile(ROOT / "laporan_model.tex", OUT / "laporan_model.tex")

    # --- jalankan alat bila ada ---
    for tool in ("gnuplot", "pdflatex"):
        if not shutil.which(tool):
            print(f"[PERLU VERIFIKASI] {tool} tidak terpasang; berkas data/.tex sudah dibuat di {OUT}")
            return 0
    subprocess.run(["gnuplot", "plot.gp"], cwd=OUT, check=True)
    for _ in range(2):
        subprocess.run(["pdflatex", "-no-shell-escape", "-interaction=nonstopmode", "-halt-on-error", "laporan_model.tex"], cwd=OUT, check=True)
    man = {n: sha(OUT / n) for n in ("lipatan.dat", "kerancuan.dat", "nilai.tex", "laporan_model.pdf")}
    man["sumber"] = {n: sha(SRC / n) for n in ("metrik_model.json", "metrik_baseline.json", "matriks_model_int8.csv", "paritas_host.csv", "paritas_papan.csv")}
    (OUT / "manifest.json").write_text(json.dumps(man, indent=2) + "\n", encoding="utf-8")
    return 0


if __name__ == "__main__":
    sys.exit(main())
