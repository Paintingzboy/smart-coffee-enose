"""Check IoT5 ingestion against a local, freshly started backend."""
import argparse
import json
import os
from concurrent.futures import ThreadPoolExecutor
from datetime import datetime, timezone
from urllib.error import HTTPError
from urllib.request import Request, urlopen
from uuid import uuid4


def request(url, headers, body=None):
    try:
        with urlopen(Request(url, data=body, headers=headers), timeout=10) as res:
            return res.status, json.load(res)
    except HTTPError as res:
        with res:
            return res.code, json.load(res)


def run(base_url, device_key, operator_key):
    status_url = base_url + "/api/iot5/status"
    auth = {"X-Operator-Key": operator_key}
    code, before = request(status_url, auth)
    assert code == 200, before
    endpoint = base_url + "/api/iot5/inference"
    headers = {
        "Content-Type": "application/json",
        "X-Device-Key": device_key,
        "X-IoT5-Topic": "iot5/lab/g01-b01/telemetry/inference",
    }
    sample = {
        "schema_version": "1.0", "device_id": "g01-b01", "msg_id": uuid4().hex,
        "ts": datetime.now(timezone.utc).isoformat(), "ts_sync": True,
        "uptime_ms": 100, "fw_version": "0.0.0", "mode": "replay", "synthetic": True,
        "model_id": "test-only", "model_sha256": "0" * 64, "tugas": "klasifikasi",
        "label": "contoh", "label_idx": 0, "skor": [1.0], "nilai": None,
        "nilai_satuan": None, "latensi_inferensi_us": 10, "sumber_cuplikan": "fixture",
    }

    def send(body):
        if not isinstance(body, bytes):
            body = json.dumps(body).encode()
        return request(endpoint, headers, body)

    with ThreadPoolExecutor(4) as pool:
        responses = list(pool.map(send, [sample] * 4))
    codes = sorted(code for code, _ in responses)
    assert codes == [200, 200, 200, 201], responses
    print("Deduplikasi paralel: 1 diterima, 3 duplikat")

    regression = dict(sample, msg_id=uuid4().hex, tugas="regresi", label=None,
                      label_idx=None, skor=None, nilai={"etilena": 1.0},
                      nilai_satuan="ppm", ts_sync=False, ts="1970-01-01T00:00:00Z")
    code, result = send(regression)
    assert code == 201, result
    print("Regresi sintetis dengan ts_sync=false: diterima")

    missing = dict(sample)
    del missing["msg_id"]
    cases = [
        (b"{broken", 422, "json_tidak_sah"),
        (dict(sample, schema_version="2.0"), 422, "versi_tidak_dikenal"),
        (missing, 422, "medan_hilang: msg_id"),
        (dict(sample, device_id="g99-b99"), 422, "id_tidak_cocok"),
        (b" " * 4097, 413, "terlalu_besar"),
        (dict(sample, skor=[2.0]), 422, "tipe_atau_nilai_salah: skor"),
        (dict(regression, nilai={"etilena": "bukan angka"}), 422,
         "tipe_atau_nilai_salah: nilai"),
    ]
    for body, expected_code, expected_reason in cases:
        code, result = send(body)
        assert (code, result) == (
            expected_code, {"outcome": "rejected", "reason": expected_reason}
        ), (code, result)
        print(f"Penolakan {expected_reason}: sesuai")

    code, after = request(status_url, auth)
    assert code == 200, after
    expected = dict(received=12, accepted=2, rejected=7, duplicates=3,
                    storage_errors=0, stored=2, dead_letters=7)
    delta = {key: after[key] - before[key] for key in expected}
    assert delta == expected, (delta, expected)
    print(json.dumps(delta, sort_keys=True))
    status, filtered = request(base_url + "/api/iot5/monitor?mode=replay&synthetic=true&device=g01-b01", {})
    assert status == 200 and any(row["payload"]["msg_id"] == sample["msg_id"] for row in filtered["inference"])
    assert request(base_url + "/api/iot5/monitor?mode=invalid", {})[0] == 400
    dead_url = base_url + "/api/iot5/dead-letters"
    assert request(dead_url, {})[0] == 401
    code, dead = request(dead_url, auth)
    assert code == 200 and {r["code"] for r in dead} == {f"V{i}" for i in range(1, 7)}
    assert any(bytes.fromhex(r["payload_hex"]) == b" " * 4097 for r in dead)
    hostile = dict(sample, msg_id=uuid4().hex, label="\\input{secret}")
    assert send(hostile) == (422, {"outcome": "rejected", "reason": "tipe_atau_nilai_salah: label"})
    print("Filter log, akses surat mati, muatan utuh V1-V6, dan allowlist teks: lulus")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--url", default="http://127.0.0.1:3000")
    args = parser.parse_args()
    if not all(os.getenv(name) for name in ("DEVICE_API_KEY", "OPERATOR_KEY")):
        parser.error("Set DEVICE_API_KEY dan OPERATOR_KEY yang sama dengan backend uji")
    run(args.url.rstrip("/"), os.environ["DEVICE_API_KEY"], os.environ["OPERATOR_KEY"])
