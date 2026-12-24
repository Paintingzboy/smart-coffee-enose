"""Prepare the UCI D1 dataset card and five-fold test manifest."""
import argparse
import csv
import gzip
import hashlib
import json
import zipfile
from collections import Counter
from datetime import datetime, timezone
from pathlib import Path

import numpy as np
from sklearn.model_selection import GroupKFold

ROOT = Path(__file__).resolve().parents[2]
DATA = ROOT / "data" / "D1"
RESULTS = ROOT / "hasil" / "D1"
DOI = "10.24432/C5BG7G"
SEED = 20262027
FEATURES = [
    f"S{sensor}_r{cycle}_{band}"
    for band in ("Alf", "Ahf")
    for sensor in range(1, 17)
    for cycle in range(1, 14)
]


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def find_one(directory, pattern):
    matches = sorted(directory.rglob(pattern))
    if len(matches) != 1:
        raise ValueError(f"Harus ada satu {pattern} di {directory}, ditemukan {len(matches)}")
    return matches[0]


def read_features(path):
    with path.open(newline="", encoding="utf-8-sig") as stream:
        reader = csv.DictReader(stream)
        required = {"exp", "batch", "lab", *FEATURES}
        missing = required.difference(reader.fieldnames or ())
        if missing:
            raise ValueError(f"Kolom wajib hilang: {sorted(missing)}")
        rows = list(reader)
    ids = np.array([int(row["exp"]) for row in rows])
    batches = np.array([row["batch"] for row in rows])
    labels = np.array([row["lab"] for row in rows])
    values = np.array([[float(row[col]) for col in FEATURES] for row in rows])
    if (
        len(rows) != 58
        or len(set(ids)) != len(rows)
        or len(set(batches)) != 5
        or len(set(labels)) != 12
        or "" in batches
        or "" in labels
        or not np.isfinite(values).all()
    ):
        raise ValueError("Isi features.csv tidak cocok dengan metadata D1")
    return ids, batches, labels, values


def count_raw(path):
    with gzip.open(path, "rt", newline="", encoding="utf-8-sig") as stream:
        reader = csv.reader(stream)
        header = next(reader)
        if header[:2] != ["sensor", "sample"] or len(header) != 7509:
            raise ValueError("Header rawdata.csv.gz tidak cocok dengan format D1")
        pairs = set()
        for row in reader:
            if len(row) != len(header):
                raise ValueError("Baris rawdata.csv.gz memiliki jumlah kolom yang salah")
            pair = (int(row[0]), int(row[1]))
            if pair in pairs:
                raise ValueError(f"Pasangan sensor/sampel berulang: {pair}")
            pairs.add(pair)
    expected = {(sensor, sample) for sensor in range(1, 17) for sample in range(1, 59)}
    if pairs != expected:
        raise ValueError("rawdata.csv.gz tidak memuat kombinasi 16 sensor dan 58 sampel")
    return len(pairs)


def prepare(download_date):
    feature_path = find_one(DATA, "features.csv")
    raw_path = find_one(DATA, "rawdata.csv.gz")
    zip_path = find_one(DATA, "*.zip")
    file_hashes = {path: digest(path) for path in (zip_path, feature_path, raw_path)}
    with zipfile.ZipFile(zip_path) as archive:
        for path in (feature_path, raw_path):
            with archive.open(path.name) as entry:
                if hashlib.file_digest(entry, "sha256").hexdigest() != file_hashes[path]:
                    raise ValueError(f"{path.name} berbeda dari isi ZIP")
    ids, batches, labels, values = read_features(feature_path)
    raw_rows = count_raw(raw_path)

    RESULTS.mkdir(parents=True, exist_ok=True)
    manifest_path = RESULTS / "manifes_uji.json"
    hash_path = RESULTS / "manifes_uji.json.sha256"
    if manifest_path.exists() or hash_path.exists():
        raise FileExistsError("Manifes sudah ada. File pembagian dipertahankan.")
    classes = sorted(set(labels))
    folds = []
    for train, test in GroupKFold(n_splits=5).split(values, labels, batches):
        folds.append({
            "batch_latih": sorted(set(batches[train])),
            "batch_uji": sorted(set(batches[test])),
            "exp_latih": sorted(ids[train].tolist()),
            "exp_uji": sorted(ids[test].tolist()),
            "kelas_absen_di_uji": sorted(set(classes).difference(labels[test])),
        })
    manifest = {
        "schema_version": "1.0",
        "dataset": "D1",
        "dataset_doi": DOI,
        "fitur_sha256": file_hashes[feature_path],
        "protokol": "GroupKFold 5 lipatan berdasarkan batch",
        "unit_id": "exp",
        "seed": SEED,
        "dibuat_pada_utc": datetime.now(timezone.utc).isoformat(timespec="seconds"),
        "fitur": FEATURES,
        "kelas": classes,
        "lipatan": folds,
    }
    manifest_path.write_bytes((json.dumps(manifest, indent=2) + "\n").encode("utf-8"))
    hash_path.write_text(f"{digest(manifest_path)}  {manifest_path.name}\n", encoding="utf-8")

    checksums = [f"{value}  {path.relative_to(DATA).as_posix()}" for path, value in file_hashes.items()]
    (DATA / "checksums.sha256").write_text("\n".join(checksums) + "\n", encoding="utf-8")
    class_counts = "\n".join(f"| {name} | {n} |" for name, n in sorted(Counter(labels).items()))
    batch_counts = "\n".join(f"| {name} | {n} |" for name, n in sorted(Counter(batches).items()))
    card = f"""# Kartu data D1 ? Gas Sensor Array Under Flow Modulation

- Sumber: UCI Machine Learning Repository, DOI [{DOI}](https://doi.org/{DOI}).
- Donatur: Andrey Ziyatdinov dan Jordi Fonollosa. Lisensi: CC BY 4.0.
- Tanggal unduh: {download_date}.
- Artikel asal: Ziyatdinov dkk., *Bioinspired early detection through gas flow
  modulation in chemo-sensory systems*, Sensors and Actuators B: Chemical, 2015.
- SHA-256 arsip dan kedua berkas ekstraksi: [checksums.sha256](checksums.sha256).
  Kedua berkas ekstraksi cocok dengan isi ZIP.
- Hitungan lokal: {len(ids)} eksperimen unik di features.csv, {len(classes)} kelas,
  {len(set(batches))} batch, dan {raw_rows} baris sensor ? sampel di rawdata.csv.gz
  (16 kanal untuk masing-masing dari 58 sampel, 7.500 titik per baris).
- Features.csv dan rawdata.csv.gz merepresentasikan sampel yang sama pada
  granularitas berbeda. Hitungan 58 eksperimen sesuai metadata UCI.
- Masukan P1: {len(FEATURES)} amplitudo Alf dan Ahf dari siklus 1?13. Kolom
  S*_max dan metadata dikecualikan. Label adalah lab, grup adalah batch,
  dan ID eksperimen adalah exp. Semua fitur yang dipilih bernilai hingga.

| Batch | Sampel |
| --- | ---: |
{batch_counts}

| Kelas | Sampel |
| --- | ---: |
{class_counts}
"""
    (DATA / "kartu_data_D1.md").write_text(card, encoding="utf-8")
    print(f"D1: {len(ids)} eksperimen, {len(classes)} kelas, {len(folds)} batch, {len(FEATURES)} fitur.")
    print(f"Manifes: {manifest_path}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--tanggal-unduh", default="belum dikonfirmasi",
                        help="Tanggal unduh sebenarnya, dalam format YYYY-MM-DD.")
    args = parser.parse_args()
    prepare(args.tanggal_unduh)
