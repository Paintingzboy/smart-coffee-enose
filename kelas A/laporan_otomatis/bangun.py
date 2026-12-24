"""Bangun laporan IoT5 dari Azure SQL dengan periode UTC yang eksplisit."""
import argparse
from collections import Counter, defaultdict
from datetime import datetime, timezone
import hashlib
import json
from math import isfinite, sqrt
import os
from pathlib import Path
import re
import shutil
import subprocess

ROOT = Path(__file__).resolve().parent
SAFE_FIELD = re.compile(r"[A-Za-z0-9 ._:/-]{1,128}\Z")
INTEGER = re.compile(r"\d{1,18}\Z")
ESCAPE = {"\\": r"\textbackslash{}", "{": r"\{", "}": r"\}", "$": r"\$", "&": r"\&",
          "#": r"\#", "_": r"\_", "%": r"\%", "^": r"\textasciicircum{}", "~": r"\textasciitilde{}"}


def tex(text):
    return "".join(ESCAPE.get(char, char) for char in str(text))


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def utc(text):
    when = datetime.fromisoformat(text)
    if when.utcoffset() != timezone.utc.utcoffset(None):
        raise argparse.ArgumentTypeError("Gunakan timestamp UTC dengan Z atau +00:00")
    return when


def rows_from(text):
    for line in text.splitlines():
        if not line.strip():
            continue
        parts = [field.strip() for field in line.split("|")]
        if len(parts) != 5:
            raise ValueError("Bentuk baris SQL tidak sesuai")
        kind, device, field, category, number = parts
        if not all(SAFE_FIELD.fullmatch(x) for x in (kind, device, field, category)):
            raise ValueError("Teks dari SQL di luar allowlist")
        if not INTEGER.fullmatch(number):
            raise ValueError("Nilai SQL wajib bilangan bulat nonsintetis yang valid")
        yield kind, device, field, category, int(number)


def quantile(values, p):
    i = (len(values) - 1) * p
    lo = int(i)
    return values[lo] + (values[min(lo + 1, len(values) - 1)] - values[lo]) * (i - lo)


def comparison(labels):
    groups = defaultdict(lambda: defaultdict(Counter))
    for (device, fw, label), count in labels.items():
        groups[fw][device][label] += count
    results = []
    for fw, devices in sorted(groups.items()):
        classes = sorted(set().union(*(r.keys() for r in devices.values())))
        if len(devices) < 2 or len(classes) < 2:
            continue
        table = [[counts[label] for label in classes] for counts in devices.values()]
        total = sum(map(sum, table))
        totals = list(map(sum, zip(*table, strict=True)))
        expected = [[sum(row) * subtotal / total for subtotal in totals] for row in table]
        if any(e < 5 for row in expected for e in row):
            results.append({"fw": fw, "status": "expected_below_5"})
            continue
        from scipy.stats import chi2_contingency
        test = chi2_contingency(table, correction=False)
        effect = sqrt(float(test.statistic) / (total * min(len(devices) - 1, len(classes) - 1)))
        results.append({"fw": fw, "status": "independence_review", "chi2": float(test.statistic),
                        "p": float(test.pvalue), "cramers_v": effect, "n": total})
    return results


def stats(raw):
    health, availability, labels, latencies, ota = Counter(), {}, Counter(), defaultdict(list), defaultdict(dict)
    for kind, device, field, category, n in rows_from(raw):
        if kind == "ingestion" and category in {"accepted", "rejected", "duplicate"}:
            health[device, datetime.fromisoformat(field), category] += n
        elif kind == "availability" and field in {"online", "offline"} and INTEGER.fullmatch(category):
            availability.setdefault(device, {})[field] = {"episodes": int(category), "seconds": n}
        elif kind == "label":
            labels[device, field, category] += n
        elif kind == "latency":
            latencies[device].append(n / 1000)
        elif kind == "ota" and category in {"IDLE", "OFFERED", "DOWNLOADING", "VERIFYING",
                                               "READY_TO_BOOT", "REBOOTING", "SELF_TEST", "CONFIRMED",
                                               "FAILED", "ROLLED_BACK"}:
            ota[field, device][category] = ota[field, device].get(category, 0) + n
        else:
            raise ValueError("Kelas hasil SQL tidak sesuai kontrak agregasi")
    return health, availability, labels, latencies, ota


def summary(data):
    health, availability, labels, latencies, ota = data
    buckets = [{"device": dev, "hour_utc": hour.isoformat() + "Z", "outcome": outcome, "count": n}
               for (dev, hour, outcome), n in sorted(health.items())]
    campaign = defaultdict(dict)
    for (name, device), states in ota.items():
        campaign[name][device] = states
    counts = Counter()
    for (_, _, outcome), n in health.items():
        counts[outcome] += n
    received = counts.total()
    return {
        "health": buckets, "received": received, "valid": counts["accepted"],
        "rejected": counts["rejected"], "duplicates": counts["duplicate"],
        "rejection_rate": counts["rejected"] / received if received else None,
        "availability": availability,
        "distribution": [{"device": d, "firmware": fw, "label": l, "count": n}
                         for (d, fw, l), n in sorted(labels.items())],
        "latency_ms": {d: {"n": len(v), "median": quantile(sorted(v), .5), "p95": quantile(sorted(v), .95),
                           "max": max(v)} for d, v in sorted(latencies.items())},
        "ota": {name: {
            "targets": len(device_states),
            "confirmed": sum("CONFIRMED" in states for states in device_states.values()),
            "failed": sum("FAILED" in states for states in device_states.values()),
            "rolled_back": sum("ROLLED_BACK" in states for states in device_states.values()),
            "average_state_seconds": {
                state: sum(items) / len(items) for state in set().union(*(states.keys() for states in device_states.values()))
                if (items := [s[state] for s in device_states.values() if state in s])
            },
        } for name, device_states in sorted(campaign.items())},
        "comparison": comparison(labels),
    }


def table(headers, rows):
    if not rows:
        return "Data belum tersedia pada periode ini."
    return (r"\begin{tabular}{" + "l" * len(headers) + "}\n\\toprule\n" +
            " & ".join(tex(col) for col in headers) + r" \\" + "\n\\midrule\n" +
            "\n".join(" & ".join(tex(value) for value in row) + r" \\" for row in rows) +
            "\n\\bottomrule\n\\end{tabular}")


def build_tex(out, result, first, last, mode, figures):
    avail = []
    for device, states in sorted(result["availability"].items()):
        on = states.get("online", {}).get("seconds", 0)
        off = states.get("offline", {}).get("seconds", 0)
        ratio = f"{100 * on / (on + off):.1f}%" if on + off else "—"
        avail.append((device, ratio, states.get("offline", {}).get("episodes", 0), off))
    comparison_rows = [(r["fw"], f"{r['p']:.4g}", f"{r['cramers_v']:.3f}") for r in result["comparison"] if "p" in r]
    macros = {
        "Window": tex(f"{first.isoformat()} sampai {last.isoformat()}"),
        "Mode": tex(mode),
        "DataHash": tex(digest(out / "sql.dat")),
        "QueryHash": tex(digest(ROOT / "query/ringkasan.sql")),
        "Ingestion": table(("Diterima", "Valid", "Ditolak", "Duplikat"), [tuple(result[name] for name in ("received", "valid", "rejected", "duplicates"))]),
        "Availability": table(("Perangkat", "Proporsi daring", "Episode luring", "Detik luring"), avail),
        "Distribution": table(("Perangkat", "Firmware", "Label", "Frekuensi"),
                              [(r["device"], r["firmware"], r["label"], r["count"]) for r in result["distribution"]]),
        "Latency": table(("Perangkat", "N", "Median ms", "P95 ms", "Maks ms"),
                         [(dev, r["n"], f"{r['median']:.3f}", f"{r['p95']:.3f}", f"{r['max']:.3f}") for dev, r in result["latency_ms"].items()]),
        "OTA": table(("Kampanye", "Target", "Confirmed", "Failed", "Rollback"),
                     [(name, r["targets"], r["confirmed"], r["failed"], r["rolled_back"]) for name, r in result["ota"].items()]),
        "Comparison": (r"$H_0$: distribusi label sama antarperangkat pada versi yang sama. "
                       r"$H_1$: sedikitnya satu distribusi berbeda. Uji $\chi^2$ membutuhkan observasi independen dan frekuensi harapan minimal 5. "
                       r"Replay berulang dapat melanggar independensi; nilai $p$ berikut bersifat eksploratif. \par " +
                       table(("Firmware", "Nilai p", "Cram\'er V"), comparison_rows)),
        "IngestionFigure": r"\par\includegraphics[width=\linewidth]{ingestion.pdf}" if figures[0] else "",
        "LatencyFigure": r"\par\includegraphics[width=\linewidth]{latensi.pdf}" if figures[1] else "",
    }
    (out / "nilai.tex").write_text("".join(fr"\newcommand{{\Report{name}}}{{{body}}}" + "\n" for name, body in macros.items()), encoding="utf-8")


def plot_data(out, data, first):
    health, _, _, latencies, _ = data
    hours = defaultdict(Counter)
    for (_, hour, outcome), n in health.items():
        hours[hour][outcome] += n
    (out / "ingestion.dat").write_text("".join(
        f"{(hour.replace(tzinfo=timezone.utc) - first).total_seconds() / 3600:.5f} {g['accepted']} {g['rejected']} {g['duplicate']}\n"
        for hour, g in sorted(hours.items())), encoding="ascii")
    values = sorted(v for group in latencies.values() for v in group)
    if not all(isfinite(v) for v in values):
        raise ValueError("Latensi di luar rentang")
    (out / "latensi.dat").write_text("".join(f"{v:.3f} {i / len(values):.8f}\n" for i, v in enumerate(values, 1)), encoding="ascii")
    return bool(hours), bool(values)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--awal", type=utc, required=True)
    parser.add_argument("--akhir", type=utc, required=True)
    parser.add_argument("--mode", choices=["replay", "live"], required=True)
    parser.add_argument("--out", type=Path, default=ROOT / "build")
    args = parser.parse_args()
    if not (0 < (args.akhir - args.awal).total_seconds() <= 31 * 86400):
        parser.error("Jendela laporan harus lebih dari 0 dan maksimal 31 hari")
    for command in ("sqlcmd", "gnuplot", "pdflatex"):
        if not shutil.which(command):
            parser.error(f"[PERLU VERIFIKASI] Alat {command} tidak ditemukan")
    env = dict(os.environ)
    for name in ("DATABASE_HOST", "DATABASE_USER", "DATABASE_NAME", "SQLCMDPASSWORD"):
        if not env.get(name):
            parser.error(f"{name} wajib tersedia dari lingkungan")
    query = ROOT / "query/ringkasan.sql"
    sql = subprocess.run(["sqlcmd", "-b", "-S", env["DATABASE_HOST"], "-U", env["DATABASE_USER"],
                          "-d", env["DATABASE_NAME"], "-h", "-1", "-W", "-s", "|", "-f", "65001",
                          "-i", str(query), "-v", f"AWAL={args.awal.replace(tzinfo=None).isoformat()}",
                          f"AKHIR={args.akhir.replace(tzinfo=None).isoformat()}", f"MODE={args.mode}"],
                         env=env, check=True, stdout=subprocess.PIPE).stdout.decode("utf-8-sig")
    out = args.out.resolve()
    out.mkdir(parents=True, exist_ok=True)
    data = stats(sql)
    result = summary(data)
    (out / "sql.dat").write_text(sql, encoding="utf-8")
    (out / "stat.json").write_text(json.dumps(result, indent=2, allow_nan=False) + "\n", encoding="utf-8")
    figures = plot_data(out, data, args.awal)
    subprocess.run(["gnuplot", "-e", f"show_ingest={int(figures[0])};show_latency={int(figures[1])}",
                    str(ROOT / "plot.gp")], cwd=out, check=True)
    build_tex(out, result, args.awal, args.akhir, args.mode, figures)
    shutil.copyfile(ROOT / "laporan.tex", out / "laporan.tex")
    subprocess.run(["pdflatex", "-no-shell-escape", "-interaction=nonstopmode", "-halt-on-error",
                    "laporan.tex"], cwd=out, check=True)
    artifacts = {name: digest(out / name) for name in ("sql.dat", "stat.json", "nilai.tex", "laporan.pdf")}
    manifest = {"awal_utc": args.awal.isoformat(), "akhir_utc": args.akhir.isoformat(), "mode": args.mode,
                "query_sha256": digest(query), "artifacts": artifacts}
    (out / "manifest.json").write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()
