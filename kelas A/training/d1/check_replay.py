"""Compare D1_RESULT output from Rust with the saved Python int8 reference."""
import argparse
import csv
import json
import math
import subprocess
from pathlib import Path
from time import monotonic, sleep

from siapkan import RESULTS, digest
from train_model import PARITY_TOLERANCE


def validate(output, source):
    artifact = RESULTS / "model_int8.json"
    model_hash = digest(artifact)
    labels = json.loads(artifact.read_text(encoding="utf-8"))["classes"]
    with (RESULTS / "vektor_acuan.csv").open(newline="", encoding="utf-8") as stream:
        expected = {row["id"]: row for row in csv.DictReader(stream)}
    if len(expected) < 100:
        raise ValueError("Diperlukan minimal 100 vektor paritas")

    rows = []
    for line in output.splitlines():
        prefix = line.find("D1_RESULT,")
        if prefix == -1:
            continue
        _, ident, prediction, _, found_hash, *scores = line[prefix:].split(",")
        reference = expected.pop(ident, None)
        if reference is None or found_hash != model_hash or len(scores) != len(labels):
            raise ValueError(f"ID ganda, model salah, atau jumlah skor tidak cocok: {ident}")
        actual = [float(score) for score in scores]
        if not all(math.isfinite(value) for value in actual):
            raise ValueError(f"Skor tidak hingga: {ident}")
        differences = [abs(value - float(reference[f"skor_{label}"]))
                       for label, value in zip(labels, actual, strict=True)]
        rows.append((ident, reference["asal"], reference["label_acuan"], prediction,
                     max(differences), sum(differences) / len(differences)))
    if expected:
        raise ValueError(f"{len(expected)} vektor belum ada di log")
    path = RESULTS / f"paritas_{source}.csv"
    with path.open("w", newline="", encoding="utf-8") as stream:
        writer = csv.writer(stream)
        writer.writerow(("id", "asal", "label_acuan", "label_rust", "selisih_maks", "selisih_rata_rata"))
        writer.writerows(rows)
    maximum = max(row[4] for row in rows)
    average = sum(row[5] for row in rows) / len(rows)
    disagreements = sum(row[2] != row[3] for row in rows)
    print(f"{source}: {len(rows)} vektor; selisih maks {maximum:.9g}; "
          f"rata-rata {average:.9g}; label berbeda {disagreements}")
    if maximum > PARITY_TOLERANCE or disagreements:
        raise SystemExit("Paritas melampaui ambang yang ditetapkan")


def run_serial(port, baud, startup_seconds):
    commands = (RESULTS / "replay_d1.txt").read_text(encoding="utf-8").splitlines()
    log = RESULTS / "replay_papan.log"
    send_serial_commands(port, baud, startup_seconds, commands, log)
    return log.read_text(encoding="utf-8")


def send_serial_commands(port, baud, startup_seconds, commands, log, on_response=None):
    try:
        import serial
    except ImportError:
        raise SystemExit("Untuk replay di papan, instal pyserial dengan Python yang sama") from None

    with serial.Serial(port, baud, timeout=0.5, write_timeout=10) as device, log.open(
        "w", encoding="utf-8"
    ) as stream:
        sleep(startup_seconds)
        device.write(b"\n")
        device.reset_input_buffer()
        for command in commands:
            ident = command.split("|", 2)[1]
            expected = f"D1_RESULT,{ident},"
            device.write((command + "\n").encode("ascii"))
            deadline = monotonic() + 10
            while monotonic() < deadline:
                line = device.readline().decode("utf-8", errors="replace")
                stream.write(line)
                if expected in line:
                    stream.flush()
                    break
            else:
                raise TimeoutError(f"Belum ada jawaban {ident}; log parsial tersimpan di {log}")
            if on_response is not None:
                on_response(ident)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    options = parser.add_mutually_exclusive_group(required=True)
    options.add_argument("--host", type=Path, help="File executable dari replay_host.rs")
    options.add_argument("--log-papan", type=Path, help="Log serial ESP32 yang berisi D1_RESULT")
    options.add_argument("--port", help="Port serial ESP32 untuk mengirim seluruh vektor")
    parser.add_argument("--baud", type=int, default=115200)
    parser.add_argument("--startup-seconds", type=float, default=50)
    args = parser.parse_args()
    if args.host:
        commands = (RESULTS / "replay_d1.txt").read_text(encoding="utf-8")
        result = subprocess.run([str(args.host.resolve())], input=commands, capture_output=True,
                                check=True, text=True, encoding="utf-8")
        validate(result.stdout, "host")
    elif args.port:
        if args.startup_seconds < 0:
            parser.error("--startup-seconds harus nol atau lebih")
        validate(run_serial(args.port, args.baud, args.startup_seconds), "papan")
    else:
        validate(args.log_papan.read_text(encoding="utf-8"), "papan")


if __name__ == "__main__":
    main()
