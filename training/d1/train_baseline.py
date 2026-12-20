"""Evaluate a fixed logistic regression baseline on the D1 test manifest."""
import csv
import json
import platform
from importlib.metadata import version

import numpy as np
from sklearn.linear_model import LogisticRegression
from sklearn.metrics import accuracy_score, confusion_matrix, precision_recall_fscore_support
from sklearn.pipeline import make_pipeline
from sklearn.preprocessing import StandardScaler

from siapkan import DATA, FEATURES, RESULTS, SEED, digest, find_one, read_features

BASELINE = {"C": 1.0, "solver": "lbfgs", "max_iter": 2000, "random_state": SEED}


def write_csv(path, headers, rows):
    with path.open("w", newline="", encoding="utf-8") as stream:
        writer = csv.writer(stream)
        writer.writerow(headers)
        writer.writerows(rows)


def checked_folds(path, features_path, ids, batches, labels):
    recorded_hash = path.with_suffix(".json.sha256").read_text(encoding="utf-8").split()[0]
    if digest(path) != recorded_hash:
        raise ValueError("SHA-256 manifes uji berbeda")
    manifest = json.loads(path.read_text(encoding="utf-8"))
    if (
        manifest["fitur_sha256"] != digest(features_path)
        or manifest["fitur"] != FEATURES
        or manifest["kelas"] != sorted(set(labels))
        or manifest["seed"] != SEED
    ):
        raise ValueError("Dataset atau konfigurasi baseline berbeda dari manifes")
    seen = set()
    for fold in manifest["lipatan"]:
        if len(fold["batch_uji"]) != 1:
            raise ValueError("Satu lipatan harus memiliki satu batch uji")
        batch = fold["batch_uji"][0]
        if batch in seen or batch not in batches:
            raise ValueError(f"Batch uji berulang atau tak dikenal: {batch}")
        seen.add(batch)
        test = batches == batch
        if (
            sorted(ids[test].tolist()) != fold["exp_uji"]
            or sorted(ids[~test].tolist()) != fold["exp_latih"]
            or sorted(set(batches[~test])) != fold["batch_latih"]
        ):
            raise ValueError(f"Keanggotaan lipatan {batch} berbeda dari pembagian per batch")
        yield batch, ~test, test
    if seen != set(batches):
        raise ValueError("Tidak semua batch masuk lipatan uji")


def main():
    path = find_one(DATA, "features.csv")
    ids, batches, labels, features = read_features(path)
    manifest_path = RESULTS / "manifes_uji.json"
    folds = list(checked_folds(manifest_path, path, ids, batches, labels))
    classes = sorted(set(labels))
    scores, predictions = [], []
    all_truth, all_predicted = [], []
    for batch, train, test in folds:
        model = make_pipeline(StandardScaler(), LogisticRegression(**BASELINE))
        model.fit(features[train], labels[train])
        truth = labels[test]
        predicted = model.predict(features[test])
        present = sorted(set(truth))
        precision, recall, f1, support = precision_recall_fscore_support(
            truth, predicted, labels=classes, zero_division=0
        )
        present_indices = [classes.index(label) for label in present]
        class_metrics = {
            label: {"precision": float(p), "recall": float(r), "f1": float(f), "support": int(n)}
            for label, p, r, f, n in zip(classes, precision, recall, f1, support, strict=True)
        }
        scores.append({
            "batch_uji": batch,
            "n_latih": int(train.sum()),
            "n_uji": int(test.sum()),
            "macro_f1": float(np.mean(f1[present_indices])),
            "balanced_accuracy": float(np.mean(recall[present_indices])),
            "akurasi": float(accuracy_score(truth, predicted)),
            "kelas_absen_di_uji": sorted(set(classes).difference(present)),
            "kelas_absen_di_latih": sorted(set(classes).difference(labels[train])),
            "metrik_per_kelas": class_metrics,
            "matriks_kerancuan": confusion_matrix(truth, predicted, labels=classes).tolist(),
        })
        predictions.extend(zip(ids[test].tolist(), batches[test], truth, predicted, strict=True))
        all_truth.extend(truth)
        all_predicted.extend(predicted)

    metrics = ("macro_f1", "balanced_accuracy", "akurasi")
    summary = {}
    for name in metrics:
        values = [fold[name] for fold in scores]
        summary[name] = {"rata_rata": float(np.mean(values)), "sd_lipatan": float(np.std(values, ddof=1))}
    counts = confusion_matrix(all_truth, all_predicted, labels=classes)
    report = {
        "model": "StandardScaler + LogisticRegression (baseline, parameter tetap)",
        "parameter": BASELINE,
        "fitur": len(FEATURES),
        "manifes_sha256": digest(manifest_path),
        "kelas": classes,
        "lipatan": scores,
        "ringkasan": summary,
    }
    (RESULTS / "metrik_baseline.json").write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    headers = ("batch_uji", "n_latih", "n_uji", *metrics)
    write_csv(RESULTS / "skor_per_lipatan.csv", headers, ([fold[k] for k in headers] for fold in scores))
    write_csv(RESULTS / "prediksi_baseline.csv", ("exp", "batch", "label", "prediksi"), sorted(predictions))
    write_csv(RESULTS / "matriks_kerancuan.csv", ("aktual/prediksi", *classes),
              ((label, *row) for label, row in zip(classes, counts.tolist(), strict=True)))
    versions = [f"Python=={platform.python_version()}"]
    versions.extend(f"{name}=={version(name)}" for name in ("numpy", "scipy", "scikit-learn", "joblib", "threadpoolctl"))
    (RESULTS / "lingkungan.txt").write_text("\n".join(versions) + "\n", encoding="utf-8")
    for name, stat in summary.items():
        print(f"{name}: {stat['rata_rata']:.4f} (SD {stat['sd_lipatan']:.4f})")


if __name__ == "__main__":
    main()
