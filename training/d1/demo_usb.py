"""Tampilkan hasil D1 dari ESP32 lewat USB dan, bila diminta, kirim lewat MQTT."""

import argparse
import json
from getpass import getpass
from pathlib import Path
from tempfile import TemporaryDirectory

from check_replay import send_serial_commands
from siapkan import RESULTS, ROOT, digest


SAMPLES = ROOT / "firmware" / "src" / "d1_ap_demo_samples.txt"
BROKER = "mqtt.eu.thingsboard.cloud"
TOPIC = "v1/devices/me/telemetry"


def read_results(log, commands):
    sample_ids = [command.split("|", 2)[1] for command in commands]
    model_hash = digest(RESULTS / "model_int8.json")
    predictions = {}
    for line in log.splitlines():
        offset = line.find("D1_RESULT,")
        if offset < 0:
            continue
        _, sample_id, label, micros, found_hash, *_ = line[offset:].split(",")
        if sample_id not in sample_ids or sample_id in predictions or found_hash != model_hash:
            raise ValueError(f"Respons model D1 tidak cocok untuk {sample_id}")
        predictions[sample_id] = {
            "d1_sample_id": sample_id,
            "d1_label": label,
            "d1_inference_us": int(micros),
            "d1_source": "uci_replay_usb_laptop",
        }
    return [predictions[sample_id] for sample_id in sample_ids]


def publish_results(results):
    try:
        from paho.mqtt import client as mqtt
    except ImportError:
        raise SystemExit('Pasang klien MQTT dengan python -m pip install "paho-mqtt>=2,<3"') from None

    token = getpass("Access token perangkat uji ThingsBoard EU: ").strip()
    if not token:
        raise ValueError("Access token kosong")
    client = mqtt.Client(mqtt.CallbackAPIVersion.VERSION2, reconnect_on_failure=False)
    client.username_pw_set(token)
    client.tls_set()
    client.connect_timeout = 10
    client.connect(BROKER, 8883)
    client.loop_start()
    try:
        for result in results:
            publication = client.publish(TOPIC, json.dumps(result), qos=1)
            publication.wait_for_publish(timeout=10)
            if not publication.is_published():
                raise TimeoutError(f"Broker belum mengonfirmasi sampel {result['d1_sample_id']}")
            print(f"MQTT diterima broker untuk {result['d1_sample_id']}")
    finally:
        client.disconnect()
        client.loop_stop()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--port", required=True, help="Port serial ESP32, misalnya COM10")
    parser.add_argument("--mqtt", action="store_true", help="Kirim hasil ke ThingsBoard Cloud EU")
    args = parser.parse_args()

    commands = [f"D1|{sample}" for sample in SAMPLES.read_text(encoding="utf-8").splitlines() if sample]
    try:
        with TemporaryDirectory() as directory:
            log = Path(directory) / "serial.log"
            try:
                send_serial_commands(args.port, 115200, 2, commands, log)
            except TimeoutError:
                raise ValueError("ESP32 tidak menjawab. Cek port dan pastikan firmware D1 Replay aktif.") from None
            results = read_results(log.read_text(encoding="utf-8"), commands)
        for result in results:
            print(f"{result['d1_sample_id']} | {result['d1_label']} | {result['d1_inference_us']} us")
        if args.mqtt:
            publish_results(results)
    except (OSError, RuntimeError, ValueError) as error:
        parser.exit(1, f"Demo USB gagal. {error}\n")


if __name__ == "__main__":
    main()
