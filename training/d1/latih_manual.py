"""Latih model D1 secara manual, beri 1 data, simpan keluarannya di data/D1.

Contoh:
  python latih_manual.py --exp 100            # uji eksperimen nomor 12 dari dataset
  python latih_manual.py --csv sampel.csv    # uji 1 baris 416 angka (dipisah koma)
  python latih_manual.py --exp 100 --cari     # cari PCA dan C lewat GroupKFold dulu

Aturan anti-bocor: bila data berasal dari dataset (--exp), seluruh batch milik data itu
dikeluarkan dari data latih. Keluaran: data/D1/keluaran_manual.json dan keluaran_manual.csv.
"""
import argparse
import csv
import json
from datetime import datetime, timezone

import numpy as np
from sklearn.decomposition import PCA
from sklearn.linear_model import LogisticRegression
from sklearn.model_selection import GridSearchCV, GroupKFold
from sklearn.pipeline import make_pipeline
from sklearn.preprocessing import StandardScaler

from siapkan import DATA, FEATURES, SEED, digest, find_one, read_features

GRID = {"pca__n_components": [4, 8, 16], "logisticregression__C": [0.1, 1.0, 10.0]}
DIPASANG = {"pca__n_components": 4, "logisticregression__C": 10.0}  # konfigurasi di ESP32-S3
LR = {"solver": "lbfgs", "max_iter": 2000, "random_state": SEED}


def bangun(n_komponen=4, c=10.0):
    return make_pipeline(StandardScaler(), PCA(n_components=n_komponen, svd_solver="full"),
                         LogisticRegression(C=c, **LR))


def baca_csv(path):
    with open(path, newline="", encoding="utf-8-sig") as f:
        nilai = [float(x) for x in next(csv.reader(f))]
    if len(nilai) != len(FEATURES):
        raise SystemExit(f"Butuh {len(FEATURES)} angka, ditemukan {len(nilai)}")
    return np.array([nilai])


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    grup = p.add_mutually_exclusive_group(required=True)
    grup.add_argument("--exp", type=int, help="nomor eksperimen di features.csv")
    grup.add_argument("--csv", help="berkas berisi 1 baris 416 angka")
    p.add_argument("--cari", action="store_true", help="cari PCA dan C lewat GroupKFold")
    args = p.parse_args()

    sumber = find_one(DATA, "features.csv")
    ids, batches, labels, x = read_features(sumber)[:4]
    latih = np.ones(len(ids), dtype=bool)
    if args.exp is not None:
        if args.exp not in ids:
            raise SystemExit(f"Eksperimen {args.exp} tidak ada. Contoh: {ids[:5].tolist()}")
        i = int(np.where(ids == args.exp)[0][0])
        latih = batches != batches[i]  # keluarkan satu batch penuh
        sampel, label_asli, batch_uji = x[i:i + 1], str(labels[i]), str(batches[i])
    else:
        sampel, label_asli, batch_uji = baca_csv(args.csv), None, None

    if args.cari:
        cv = GroupKFold(n_splits=len(np.unique(batches[latih])))
        cari = GridSearchCV(make_pipeline(StandardScaler(), PCA(svd_solver="full"), LogisticRegression(C=1.0, **LR)),
                            GRID, cv=cv, scoring="f1_macro", error_score="raise")
        cari.fit(x[latih], labels[latih], groups=batches[latih])
        konfig = cari.best_params_
    else:
        konfig = DIPASANG
    model = bangun(konfig["pca__n_components"], konfig["logisticregression__C"])
    model.fit(x[latih], labels[latih])

    kelas = model.classes_.tolist()
    skor = model.predict_proba(sampel)[0]
    k = int(np.argmax(skor))
    hasil = {
        "waktu_utc": datetime.now(timezone.utc).isoformat(timespec="seconds"),
        "sumber_data": "dataset" if args.exp is not None else str(args.csv),
        "eksperimen": args.exp,
        "batch_dikeluarkan_dari_latih": batch_uji,
        "jumlah_data_latih": int(latih.sum()),
        "konfigurasi": konfig,
        "label_prediksi": kelas[k],
        "label_idx": k,
        "label_asli": label_asli,
        "benar": None if label_asli is None else kelas[k] == label_asli,
        "skor": {c: round(float(s), 6) for c, s in zip(kelas, skor)},
        "sha256_features": digest(sumber),
    }
    keluar = DATA / "keluaran_manual.json"
    keluar.write_text(json.dumps(hasil, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    baru = not (DATA / "keluaran_manual.csv").exists()
    with open(DATA / "keluaran_manual.csv", "a", newline="", encoding="utf-8") as f:
        w = csv.writer(f)
        if baru:
            w.writerow(["waktu_utc", "eksperimen", "label_prediksi", "label_idx", "label_asli", "skor_tertinggi"])
        w.writerow([hasil["waktu_utc"], args.exp, kelas[k], k, label_asli, f"{skor[k]:.6f}"])
    print(f"Prediksi: {kelas[k]} (indeks {k}, skor {skor[k]:.3f}); label asli: {label_asli}")
    print(f"Disimpan: {keluar}")


if __name__ == "__main__":
    main()
