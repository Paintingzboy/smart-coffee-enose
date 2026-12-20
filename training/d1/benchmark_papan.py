"""Measure ESP32 D1 inference time using the already-flashed replay firmware."""
import argparse
import csv
import json
import math
from datetime import datetime, timezone
from statistics import median
from struct import pack

from check_replay import send_serial_commands
from siapkan import FEATURES, RESULTS, digest

WARMUP = 10


def serial_feature(value):
    number = float(value)
    binary = pack("<f", number)
    for digits in range(1, 10):
        text = format(number, f".{digits}g")
        if pack("<f", float(text)) == binary:
            return text
    raise ValueError("Fitur tidak dapat dikirim sebagai f32")


def prepare_commands(count):
    with (RESULTS / "vektor_acuan.csv").open(newline="", encoding="utf-8") as stream:
        records = [row for row in csv.DictReader(stream) if row["asal"] == "rekaman_uci"]
    if not records:
        raise ValueError("Tidak ada vektor UCI dalam berkas acuan")
    payloads = [",".join(serial_feature(row[name]) for name in FEATURES) for row in records]
    commands = []
    expected = {}
    for index in range(WARMUP + count):
        sample_index = index % len(records)
        sample = records[sample_index]
        ident = f"w{index + 1}" if index < WARMUP else f"b{index + 1 - WARMUP}"
        commands.append(f"D1|{ident}|{payloads[sample_index]}")
        expected[ident] = (sample["id"], sample["label_acuan"])
    return commands, expected


def summarize(output, expected, model_hash, clock_mhz, directory):
    timings = {}
    for line in output.splitlines():
        start = line.find("D1_RESULT,")
        if start < 0:
            continue
        _, ident, label, elapsed, found_hash, *_ = line[start:].split(",")
        if ident not in expected or ident in timings or found_hash != model_hash:
            raise ValueError(f"ID berulang atau model firmware berbeda: {ident}")
        if label != expected[ident][1]:
            raise ValueError(f"Label firmware berbeda dari acuan: {ident}")
        elapsed_us = int(elapsed)
        if elapsed_us < 0:
            raise ValueError(f"Waktu inferensi negatif: {ident}")
        timings[ident] = elapsed_us

    missing = set(expected) - timings.keys()
    if missing:
        raise ValueError(f"{len(missing)} perintah belum punya hasil")
    measured = [ident for ident in expected if ident.startswith("b")]
    durations = sorted(timings[ident] for ident in measured)
    with (directory / "waktu_inferensi.csv").open("w", newline="", encoding="utf-8") as stream:
        writer = csv.writer(stream)
        writer.writerow(("pengulangan", "vektor_uci", "inferensi_us"))
        for index, ident in enumerate(measured, start=1):
            writer.writerow((index, expected[ident][0], timings[ident]))

    result = {
        "model_sha256": model_hash,
        "cpu_mhz_dari_log_boot": clock_mhz,
        "kondisi_cache": "setelah 10 pemanasan; cache tidak di-flush antar pengulangan",
        "pemanasan": WARMUP,
        "jumlah_inferensi": len(durations),
        "median_us": median(durations),
        "p95_us": durations[math.ceil(0.95 * len(durations)) - 1],
        "maximum_us": durations[-1],
        "metode_p95": "nearest-rank",
        "cakupan": "Timer ESP32 di sekitar infer(); di luar parsing serial dan pengiriman hasil",
    }
    (directory / "ringkasan.json").write_text(json.dumps(result, indent=2) + "\n", encoding="utf-8")
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--port", required=True, help="Port ESP32, misalnya COM8")
    parser.add_argument("--clock-mhz", required=True, type=int, help="Frekuensi CPU yang tercetak di log boot")
    parser.add_argument("--repetitions", type=int, default=1000)
    parser.add_argument("--baud", type=int, default=115200)
    parser.add_argument("--startup-seconds", type=float, default=3)
    args = parser.parse_args()
    if args.repetitions < 1000 or args.clock_mhz <= 0 or args.baud <= 0:
        parser.error("Perlu minimal 1.000 pengulangan, dengan clock dan baud positif")
    if not math.isfinite(args.startup_seconds) or args.startup_seconds < 0:
        parser.error("--startup-seconds harus bernilai hingga dan minimal 0")

    commands, expected = prepare_commands(args.repetitions)
    model_hash = digest(RESULTS / "model_int8.json")
    stamp = datetime.now(timezone.utc).strftime("%Y%m%dT%H%M%S%fZ")
    directory = RESULTS / "benchmark_papan" / stamp
    directory.mkdir(parents=True)
    log = directory / "serial.log"
    transfer_seconds = sum(len(line) + 1 for line in commands) * 10 / args.baud
    print(f"{args.repetitions} inferensi + {WARMUP} pemanasan. "
          f"Pengiriman data kira-kira {transfer_seconds / 60:.1f} menit, belum termasuk respons.", flush=True)
    def show_progress(ident):
        if ident.startswith("b") and int(ident[1:]) % 100 == 0:
            print(f"{int(ident[1:])}/{args.repetitions} respons diterima", flush=True)

    send_serial_commands(args.port, args.baud, args.startup_seconds, commands, log, show_progress)
    result = summarize(log.read_text(encoding="utf-8"), expected, model_hash, args.clock_mhz, directory)
    print(f"Median {result['median_us']} us, p95 {result['p95_us']} us, "
          f"maksimum {result['maximum_us']} us.")
    print(f"Hasil: {directory}")


if __name__ == "__main__":
    main()
