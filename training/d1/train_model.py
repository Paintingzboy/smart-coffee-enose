"""Tune D1 with nested group folds and export parameters for Rust."""
import json
import subprocess

import numpy as np
from sklearn.decomposition import PCA
from sklearn.linear_model import LogisticRegression
from sklearn.metrics import accuracy_score, confusion_matrix, f1_score, recall_score
from sklearn.model_selection import GroupKFold, GridSearchCV
from sklearn.pipeline import make_pipeline
from sklearn.preprocessing import StandardScaler

from siapkan import DATA, FEATURES, RESULTS, ROOT, SEED, digest, find_one, read_features
from train_baseline import BASELINE, checked_folds, write_csv

GRID = {"pca__n_components": [4, 8, 16], "logisticregression__C": [0.1, 1.0, 10.0]}
MODEL_BUDGET_BYTES = 12 * 1024
WORK_BUDGET_BYTES = 4 * 1024
# Predeclared host parity threshold for the already quantized implementation.
PARITY_TOLERANCE = 0.0001


def macro_f1(y, predicted):
    return f1_score(y, predicted, labels=np.unique(y), average="macro", zero_division=0)


def score(model, values, labels):
    return macro_f1(labels, model.predict(values))


def tune(x, y, groups):
    estimator = make_pipeline(
        StandardScaler(),
        PCA(svd_solver="full"),
        LogisticRegression(**BASELINE),
    )
    cv = GroupKFold(n_splits=len(np.unique(groups)))
    search = GridSearchCV(estimator, GRID, cv=cv, scoring=score, error_score="raise")
    search.fit(x, y, groups=groups)
    return search


def quantize(estimator):
    scaler, pca, linear = estimator.steps[0][1], estimator.steps[1][1], estimator.steps[2][1]
    # Fuse PCA projection and its centering into the linear decision function.
    weights = (linear.coef_ @ pca.components_).astype(np.float32)
    bias = (linear.intercept_ - weights.astype(np.float64) @ pca.mean_).astype(np.float32)
    scale = np.max(np.abs(weights), axis=1) / np.float32(127.0)
    scale[scale == 0] = 1
    weights_q = np.clip(np.rint(weights / scale[:, None]), -127, 127).astype(np.int8)
    result = {
        "classes": linear.classes_.tolist(),
        "mean": scaler.mean_.astype(np.float32),
        "inverse_scale": (1 / scaler.scale_).astype(np.float32),
        "bias": bias,
        "weight_scale": scale,
        "weights": weights_q,
    }
    if sum(v.nbytes for v in result.values() if isinstance(v, np.ndarray)) > MODEL_BUDGET_BYTES:
        raise ValueError("Model int8 melebihi anggaran parameter")
    return result


def infer_quantized(model, sample):
    normalized = (sample.astype(np.float32) - model["mean"]) * model["inverse_scale"]
    accum = np.zeros(len(model["classes"]), dtype=np.float32)
    for feature, weight in zip(normalized, model["weights"].T, strict=True):
        accum += feature * weight
    logits = model["bias"] + accum * model["weight_scale"]
    scores = np.exp(logits - np.max(logits))
    return scores / scores.sum(dtype=np.float32)


def measure(y, predicted):
    present = np.unique(y)
    return {
        "macro_f1": macro_f1(y, predicted),
        "balanced_accuracy": recall_score(y, predicted, labels=present, average="macro", zero_division=0),
        "akurasi": accuracy_score(y, predicted),
    }


def freeze_commit(manifest):
    path = manifest.relative_to(ROOT).as_posix()
    commit = subprocess.check_output(
        ["git", "log", "-1", "--format=%H", "--", path], cwd=ROOT, text=True
    ).strip()
    if not commit:
        raise ValueError("Commit manifes dan SHA-256 sebelum tuning")
    for file in (manifest, manifest.with_suffix(".json.sha256")):
        rel = file.relative_to(ROOT).as_posix()
        committed = subprocess.check_output(["git", "show", f"{commit}:{rel}"], cwd=ROOT)
        if committed.replace(b"\r\n", b"\n") != file.read_bytes().replace(b"\r\n", b"\n"):
            raise ValueError(f"{rel} berbeda dari commit pembekuan")
    return commit


def main():
    manifest = RESULTS / "manifes_uji.json"
    commit = freeze_commit(manifest)
    source = find_one(DATA, "features.csv")
    ids, batches, labels, x = read_features(source)
    folds = list(checked_folds(manifest, source, ids, batches, labels))
    classes = np.unique(labels)
    results = []
    predictions = []
    for batch, train, test in folds:
        search = tune(x[train], labels[train], batches[train])
        fit = search.best_estimator_
        quantized = quantize(fit)
        python_pred = fit.predict(x[test])
        q_labels = np.array(quantized["classes"])
        q_pred = q_labels[[int(infer_quantized(quantized, sample).argmax()) for sample in x[test]]]
        truth = labels[test]
        results.append({
            "batch_uji": batch,
            "jumlah_uji": int(test.sum()),
            "parameter": search.best_params_,
            "kelas_absen_di_uji": np.setdiff1d(classes, truth).tolist(),
            "python": measure(truth, python_pred),
            "int8": measure(truth, q_pred),
        })
        predictions.extend(zip(ids[test], batches[test], truth, python_pred, q_pred, strict=True))

    columns = ("exp", "batch", "label", "prediksi_python", "prediksi_int8")
    write_csv(RESULTS / "prediksi_model.csv", columns, sorted(predictions))
    metrics = ("macro_f1", "balanced_accuracy", "akurasi")
    for variant, pred_col in (("python", 3), ("int8", 4)):
        counts = confusion_matrix([row[2] for row in predictions],
                                  [row[pred_col] for row in predictions], labels=classes)
        write_csv(RESULTS / f"matriks_model_{variant}.csv", ("aktual/prediksi", *classes),
                  ((label, *row) for label, row in zip(classes, counts.tolist(), strict=True)))
    summary = {
        variant: {
            metric: {
                "rata_rata": float(np.mean(vals)),
                "sd_lipatan": float(np.std(vals, ddof=1)),
            }
            for metric in metrics
            for vals in [[fold[variant][metric] for fold in results]]
        }
        for variant in ("python", "int8")
    }
    # Refit for deployment only. Reported metrics are exclusively outer-fold results.
    deployment = tune(x, labels, batches)
    selected = quantize(deployment.best_estimator_)
    params = {field: val.tolist() if isinstance(val, np.ndarray) else val for field, val in selected.items()}
    artifact = {
        "dataset": "D1",
        "fitur": FEATURES,
        "seed": SEED,
        "parameter_deployment": deployment.best_params_,
        "manifes_sha256": digest(manifest),
        **params,
    }
    (RESULTS / "model_int8.json").write_text(
        json.dumps(artifact, indent=2) + "\n", encoding="utf-8", newline="\n"
    )
    report = {
        "commit_manifes": commit,
        "manifes_sha256": digest(manifest),
        "grid": GRID,
        "lipatan": results,
        "ringkasan": summary,
        "deployment": deployment.best_params_,
        "parameter_bytes": sum(val.nbytes for val in selected.values() if isinstance(val, np.ndarray)),
        "anggaran_parameter_bytes": MODEL_BUDGET_BYTES,
        "anggaran_buffer_bytes": WORK_BUDGET_BYTES,
        "ambang_paritas_host": PARITY_TOLERANCE,
    }
    (RESULTS / "metrik_model.json").write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    for variant, stats in summary.items():
        print(f"{variant}: macro-F1 {stats['macro_f1']['rata_rata']:.4f}; "
              f"balanced accuracy {stats['balanced_accuracy']['rata_rata']:.4f}")


if __name__ == "__main__":
    main()
