//! Validation and ingestion for the collaborative assignment's inference messages.

use crate::{error::ApiError, routes, state::Shared};
use axum::{
    body::Bytes,
    extract::{Query, State},
    http::{HeaderMap, StatusCode},
    Json,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::{
    atomic::{AtomicU64, Ordering::Relaxed},
    LazyLock,
};

pub const VERSION: &str = "1.0";
const MAX_PAYLOAD: usize = 4096;
const INFERENCE_SCHEMA: &str = include_str!("../contracts/inference-v1.json");
static SCHEMA: LazyLock<Value> = LazyLock::new(|| {
    serde_json::from_str(INFERENCE_SCHEMA).expect("invalid embedded inference schema")
});

#[derive(Default)]
pub struct Counts {
    accepted: AtomicU64,
    rejected: AtomicU64,
    duplicates: AtomicU64,
    storage_errors: AtomicU64,
}

pub struct Inference {
    pub device_id: String,
    pub msg_id: String,
    pub mode: String,
    pub synthetic: bool,
    pub ts_sync: bool,
    pub effective_at: DateTime<Utc>,
    pub value: Value,
}

pub struct DeadLetter<'a> {
    pub topic: &'a str,
    pub received_at: DateTime<Utc>,
    pub reason: &'a str,
    pub payload: &'a [u8],
}

#[derive(Default, Deserialize)]
pub struct LogFilter {
    pub device: Option<String>,
    pub mode: Option<String>,
    pub synthetic: Option<bool>,
    pub from: Option<DateTime<Utc>>,
    pub to: Option<DateTime<Utc>>,
}

impl LogFilter {
    fn check(&self) -> Result<(), ApiError> {
        use chrono::Datelike;
        if self.device.as_deref().is_some_and(|id| !slug(id))
            || self
                .mode
                .as_deref()
                .is_some_and(|m| !matches!(m, "live" | "replay"))
            || self
                .from
                .iter()
                .chain(&self.to)
                .any(|ts| !(1..=9999).contains(&ts.year()))
            || matches!((self.from, self.to), (Some(a), Some(b)) if a >= b)
        {
            return Err(ApiError::bad_request(
                "Filter perangkat, mode, atau jendela UTC tidak sah",
            ));
        }
        Ok(())
    }
}

pub fn rejection_code(reason: &str) -> &'static str {
    match reason.split(':').next().unwrap_or_default() {
        "json_tidak_sah" => "V1",
        "versi_tidak_dikenal" => "V2",
        "medan_hilang" => "V3",
        "id_tidak_cocok" => "V5",
        "terlalu_besar" => "V6",
        _ => "V4",
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Accepted,
    Rejected,
    Duplicate,
}

pub(crate) fn slug(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
}

// Evaluate the field keywords used by the embedded schema, including nested
// array items and regression outputs.
fn matches_field(rule: &Value, value: &Value) -> bool {
    let is_type = |kind: &str| match kind {
        "string" => value.is_string(),
        "integer" => value.is_i64(),
        "number" => value.is_number(),
        "boolean" => value.is_boolean(),
        "array" => value.is_array(),
        "object" => value.is_object(),
        "null" => value.is_null(),
        _ => false,
    };
    if let Some(kind) = rule.get("type") {
        let matched = match kind {
            Value::String(name) => is_type(name),
            Value::Array(names) => names.iter().filter_map(Value::as_str).any(is_type),
            _ => false,
        };
        if !matched {
            return false;
        }
    }
    if rule.get("const").is_some_and(|expected| expected != value)
        || rule["enum"]
            .as_array()
            .is_some_and(|values| !values.contains(value))
    {
        return false;
    }
    if let Some(text) = value.as_str() {
        let len = text.chars().count() as u64;
        if rule["minLength"].as_u64().is_some_and(|bound| len < bound)
            || rule["maxLength"].as_u64().is_some_and(|bound| len > bound)
        {
            return false;
        }
        match rule["format"].as_str() {
            Some("date-time")
                if !DateTime::parse_from_rfc3339(text)
                    .is_ok_and(|ts| ts.offset().local_minus_utc() == 0) =>
            {
                return false
            }
            _ => {}
        }
        if rule["pattern"].as_str() == Some("^[a-fA-F0-9]{64}$")
            && (text.len() != 64 || !text.bytes().all(|c| c.is_ascii_hexdigit()))
        {
            return false;
        }
    }
    if let Some(n) = value.as_f64() {
        if rule["minimum"].as_f64().is_some_and(|bound| n < bound)
            || rule["maximum"].as_f64().is_some_and(|bound| n > bound)
        {
            return false;
        }
    }
    if let Some(items) = value.as_array() {
        if rule["minItems"]
            .as_u64()
            .is_some_and(|bound| (items.len() as u64) < bound)
            || rule
                .get("items")
                .is_some_and(|item_rule| items.iter().any(|item| !matches_field(item_rule, item)))
        {
            return false;
        }
    }
    if let Some(fields) = value.as_object() {
        if rule["minProperties"]
            .as_u64()
            .is_some_and(|bound| (fields.len() as u64) < bound)
            || rule.get("additionalProperties").is_some_and(|field_rule| {
                fields
                    .values()
                    .any(|field| !matches_field(field_rule, field))
            })
        {
            return false;
        }
    }
    true
}

fn validate(topic: &str, payload: &[u8], received_at: DateTime<Utc>) -> Result<Inference, String> {
    if payload.len() > MAX_PAYLOAD {
        return Err("terlalu_besar".into());
    }
    let value: Value = serde_json::from_slice(payload).map_err(|_| "json_tidak_sah")?;
    let obj = value.as_object().ok_or("tipe_salah: muatan")?;
    for field in SCHEMA["required"].as_array().unwrap() {
        let name = field.as_str().unwrap();
        if !obj.contains_key(name) {
            return Err(format!("medan_hilang: {name}"));
        }
    }
    if obj
        .keys()
        .any(|field| SCHEMA["properties"].get(field).is_none())
    {
        return Err("tipe_atau_nilai_salah: medan_tambahan".into());
    }
    if value["schema_version"]
        .as_str()
        .is_some_and(|version| version != VERSION)
    {
        return Err("versi_tidak_dikenal".into());
    }
    let check_fields = |rules: &Value| {
        for (field, rule) in rules.as_object().unwrap() {
            if !matches_field(rule, &value[field]) {
                return Err(format!("tipe_atau_nilai_salah: {field}"));
            }
        }
        Ok(())
    };
    check_fields(&SCHEMA["properties"])?;
    for field in ["fw_version", "model_id", "label", "sumber_cuplikan"] {
        if value[field].as_str().is_some_and(|s| !safe_text(s)) {
            return Err(format!("tipe_atau_nilai_salah: {field}"));
        }
    }
    if value["nilai"]
        .as_object()
        .is_some_and(|fields| fields.keys().any(|k| !safe_text(k)))
    {
        return Err("tipe_atau_nilai_salah: nilai".into());
    }
    for branch in SCHEMA["allOf"].as_array().unwrap() {
        if matches_field(&branch["if"]["properties"]["tugas"], &value["tugas"]) {
            check_fields(&branch["then"]["properties"])?;
        }
    }
    let device_id = value["device_id"].as_str().unwrap();
    let parts: Vec<_> = topic.split('/').collect();
    match parts.as_slice() {
        ["iot5", tenant, device, "telemetry", "inference"] if slug(tenant) && slug(device) => {
            if *device != device_id {
                return Err("id_tidak_cocok".into());
            }
        }
        _ => return Err("topik_tidak_didukung".into()),
    }
    let msg_id = value["msg_id"].as_str().unwrap();
    if !msg_id.bytes().all(|c| c.is_ascii_graphic()) {
        return Err("tipe_atau_nilai_salah: msg_id".into());
    }
    if let Some(idx) = value["label_idx"].as_u64() {
        if idx >= value["skor"].as_array().unwrap().len() as u64 {
            return Err("tipe_atau_nilai_salah: label_idx".into());
        }
    }
    let ts_sync = value["ts_sync"].as_bool().unwrap();
    let effective_at = if ts_sync {
        DateTime::parse_from_rfc3339(value["ts"].as_str().unwrap())
            .map_err(|_| "tipe_atau_nilai_salah: ts")?
            .with_timezone(&Utc)
    } else {
        received_at
    };
    // Azure SQL DATETIME2 supports years 0001 through 9999.
    if !(1..=9999).contains(&chrono::Datelike::year(&effective_at)) {
        return Err("tipe_atau_nilai_salah: ts".into());
    }
    Ok(Inference {
        device_id: device_id.into(),
        msg_id: msg_id.into(),
        mode: value["mode"].as_str().unwrap().into(),
        synthetic: value["synthetic"].as_bool().unwrap(),
        ts_sync,
        effective_at,
        value,
    })
}

fn safe_text(value: &str) -> bool {
    value
        .bytes()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'.' | b'_' | b' ' | b':' | b'/'))
}

pub async fn ingest(
    st: &Shared,
    topic: &str,
    body: &[u8],
) -> anyhow::Result<(Outcome, Option<String>)> {
    let received_at = Utc::now();
    let result = match validate(topic, body, received_at) {
        Ok(message) => st
            .store
            .save_iot5(topic, received_at, &message)
            .await
            .map(|inserted| {
                (
                    if inserted {
                        Outcome::Accepted
                    } else {
                        Outcome::Duplicate
                    },
                    None,
                )
            }),
        Err(reason) => st
            .store
            .save_iot5_dead_letter(&DeadLetter {
                topic,
                received_at,
                reason: &reason,
                payload: body,
            })
            .await
            .map(|()| (Outcome::Rejected, Some(reason))),
    };
    let count = match &result {
        Ok((Outcome::Accepted, _)) => &st.iot5_counts.accepted,
        Ok((Outcome::Rejected, _)) => &st.iot5_counts.rejected,
        Ok((Outcome::Duplicate, _)) => &st.iot5_counts.duplicates,
        Err(_) => &st.iot5_counts.storage_errors,
    };
    count.fetch_add(1, Relaxed);
    if let Ok((outcome, _)) = &result {
        let hint = (body.len() <= MAX_PAYLOAD)
            .then(|| serde_json::from_slice::<Value>(body).ok())
            .flatten();
        let device = topic
            .split('/')
            .nth(2)
            .filter(|s| slug(s))
            .unwrap_or("unknown");
        let mode = hint
            .as_ref()
            .and_then(|v| v["mode"].as_str())
            .filter(|m| matches!(*m, "live" | "replay"));
        let synthetic = hint.as_ref().and_then(|v| v["synthetic"].as_bool());
        let name = match outcome {
            Outcome::Accepted => "accepted",
            Outcome::Rejected => "rejected",
            Outcome::Duplicate => "duplicate",
        };
        if let Err(error) = st
            .store
            .record_iot5_attempt(device, received_at, mode, synthetic, name)
            .await
        {
            tracing::error!("Audit penerimaan IoT5 gagal: {error:#}");
        }
    }
    result
}

pub async fn receive(
    State(st): State<Shared>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    routes::require_device(&headers, &st)?;
    let topic = headers
        .get("x-iot5-topic")
        .and_then(|h| h.to_str().ok())
        .filter(|topic| topic.len() <= 256)
        .ok_or_else(|| ApiError::bad_request("X-IoT5-Topic wajib, maks. 256 byte"))?;
    let (outcome, reason) = ingest(&st, topic, &body).await?;
    let status = match outcome {
        Outcome::Accepted => StatusCode::CREATED,
        Outcome::Duplicate => StatusCode::OK,
        Outcome::Rejected if reason.as_deref() == Some("terlalu_besar") => {
            StatusCode::PAYLOAD_TOO_LARGE
        }
        Outcome::Rejected => StatusCode::UNPROCESSABLE_ENTITY,
    };
    Ok((status, Json(json!({"outcome": outcome, "reason": reason}))))
}

pub async fn status(State(st): State<Shared>, headers: HeaderMap) -> Result<Json<Value>, ApiError> {
    routes::require_operator(&headers, &st)?;
    Ok(Json(counters(&st).await?))
}

async fn counters(st: &Shared) -> anyhow::Result<Value> {
    let c = &st.iot5_counts;
    let (accepted, rejected, duplicates, storage_errors) = (
        c.accepted.load(Relaxed),
        c.rejected.load(Relaxed),
        c.duplicates.load(Relaxed),
        c.storage_errors.load(Relaxed),
    );
    let (stored, dead_letters) = st.store.iot5_totals().await?;
    Ok(json!({
        "received": accepted + rejected + duplicates + storage_errors,
        "accepted": accepted, "rejected": rejected, "duplicates": duplicates,
        "storage_errors": storage_errors, "stored": stored, "dead_letters": dead_letters,
        "counter_scope": "process"
    }))
}

pub async fn monitoring(
    State(st): State<Shared>,
    Query(filter): Query<LogFilter>,
) -> Result<Json<Value>, ApiError> {
    filter.check()?;
    let inference = st.store.iot5_log(&filter).await?;
    let alarms = st.store.iot5_dead_log(&filter, false).await?;
    let device = filter.device.as_deref();
    let events = st.store.iot5_events("alarm", device).await?;
    let states = st.store.iot5_events("state", device).await?;
    let raw = st.store.iot5_events("raw", device).await?;
    Ok(Json(
        json!({"inference": inference, "ingestion": counters(&st).await?, "alarms": alarms,
        "events": events, "states": states, "raw": raw.first()}),
    ))
}

pub async fn dead_letters(
    State(st): State<Shared>,
    headers: HeaderMap,
    Query(filter): Query<LogFilter>,
) -> Result<Json<Value>, ApiError> {
    routes::require_operator(&headers, &st)?;
    filter.check()?;
    Ok(Json(json!(st.store.iot5_dead_log(&filter, true).await?)))
}

pub const OTA_STATES: [&str; 10] = [
    "IDLE",
    "OFFERED",
    "DOWNLOADING",
    "VERIFYING",
    "READY_TO_BOOT",
    "REBOOTING",
    "SELF_TEST",
    "CONFIRMED",
    "FAILED",
    "ROLLED_BACK",
];

pub async fn device_event(
    st: &Shared,
    tenant: &str,
    device: &str,
    kind: &str,
    bytes: &[u8],
    at: DateTime<Utc>,
) -> anyhow::Result<()> {
    let topic = match kind {
        "ota" => format!("iot5/{tenant}/{device}/ota/status"),
        "state" => format!("iot5/{tenant}/{device}/state/online"),
        "alarm" => format!("iot5/{tenant}/{device}/event/alarm"),
        "raw" => format!("iot5/{tenant}/{device}/telemetry/raw"),
        "health" => format!("iot5/{tenant}/{device}/telemetry/health"),
        _ => return Ok(()),
    };
    let value = if bytes.len() <= MAX_PAYLOAD {
        serde_json::from_slice::<Value>(bytes).ok()
    } else {
        None
    };
    let reason = if bytes.len() > MAX_PAYLOAD {
        Some("terlalu_besar")
    } else if let Some(v) = &value {
        if !v.is_object() {
            Some("tipe_atau_nilai_salah: muatan")
        } else if v.get("schema_version").is_none()
            || v.get("device_id").is_none()
            || v.get("msg_id").is_none()
        {
            Some("medan_hilang: amplop")
        } else if v["schema_version"] != VERSION {
            Some("versi_tidak_dikenal")
        } else if v["device_id"] != device || !slug(device) {
            Some("id_tidak_cocok")
        } else if !v["msg_id"]
            .as_str()
            .is_some_and(|id| !id.is_empty() && id.len() <= 128 && safe_text(id))
        {
            Some("tipe_atau_nilai_salah: msg_id")
        } else if kind == "ota" && !valid_ota(v) {
            Some("tipe_atau_nilai_salah: status_ota")
        } else if kind == "state"
            && !matches!(
                (v["status"].as_str(), v["alasan"].as_str()),
                (Some("online"), Some("boot" | "reconnect"))
                    | (Some("offline"), Some("will" | "shutdown"))
            )
        {
            Some("tipe_atau_nilai_salah: status")
        } else if kind == "alarm"
            && (!matches!(
                v["jenis"].as_str(),
                Some("sensor_putus" | "ota_mandek" | "ambang_terlampaui" | "jaringan" | "sistem")
            ) || !matches!(
                v["tingkat"].as_str(),
                Some("info" | "peringatan" | "kritis")
            ) || !v["pesan"]
                .as_str()
                .is_some_and(|x| safe_text(x) && x.len() <= 200))
        {
            Some("tipe_atau_nilai_salah: alarm")
        } else if kind == "raw"
            && (!v["synthetic"].is_boolean()
                || v["mode"] != "live"
                || v["nilai_satuan"] != "LSB"
                || !v["nilai_adc"].as_array().is_some_and(|values| {
                    values.len() == 8 && values.iter().all(|v| v.is_null() || v.is_i64())
                })
                || !v["kanal"].as_array().is_some_and(|names| {
                    names.len() == 8 && names.iter().all(|v| v.as_str().is_some_and(slug))
                }))
        {
            Some("tipe_atau_nilai_salah: nilai_adc")
        } else if kind == "health" && !v["uptime_ms"].is_u64() {
            Some("tipe_atau_nilai_salah: uptime_ms")
        } else {
            None
        }
    } else {
        Some("json_tidak_sah")
    };
    if let Some(reason) = reason {
        st.store
            .save_iot5_dead_letter(&DeadLetter {
                topic: &topic,
                received_at: at,
                reason,
                payload: bytes,
            })
            .await?;
        st.iot5_counts.rejected.fetch_add(1, Relaxed);
        return Ok(());
    }
    let mut v = value.expect("validated event");
    if kind == "raw" {
        let invalid = v["nilai_adc"].as_array().is_some_and(|values| {
            values
                .iter()
                .filter_map(Value::as_i64)
                .any(|x| !(0..=32767).contains(&x))
        });
        v["di_luar_rentang"] = json!(invalid);
    }
    let inserted = st
        .store
        .save_iot5_event(device, v["msg_id"].as_str().unwrap(), kind, at, &v)
        .await?;
    let (counter, outcome) = if inserted {
        (&st.iot5_counts.accepted, "accepted")
    } else {
        (&st.iot5_counts.duplicates, "duplicate")
    };
    counter.fetch_add(1, Relaxed);
    let mode = v["mode"]
        .as_str()
        .filter(|x| matches!(*x, "live" | "replay"));
    if let Err(error) = st
        .store
        .record_iot5_attempt(device, at, mode, v["synthetic"].as_bool(), outcome)
        .await
    {
        tracing::error!("Audit event IoT5 gagal: {error:#}");
    }
    Ok(())
}

fn valid_ota(v: &Value) -> bool {
    let numeric = v["chunk_diterima"].as_u64().zip(v["chunk_total"].as_u64());
    v["state"]
        .as_str()
        .is_some_and(|state| OTA_STATES.contains(&state))
        && v["campaign_id"]
            .as_str()
            .is_some_and(|id| !id.is_empty() && id.len() <= 128 && safe_text(id))
        && v["fw_version_berjalan"]
            .as_str()
            .is_some_and(|version| !version.is_empty() && version.len() <= 64 && safe_text(version))
        && numeric.is_some_and(|(got, total)| got <= total)
        && v["alasan"].as_str().is_none_or(safe_text)
}

pub async fn ota_history(
    State(st): State<Shared>,
    Query(filter): Query<LogFilter>,
) -> Result<Json<Value>, ApiError> {
    filter.check()?;
    Ok(Json(json!(
        st.store
            .iot5_events("ota", filter.device.as_deref())
            .await?
    )))
}

pub async fn report_metadata() -> Json<Value> {
    use sha2::{Digest, Sha256};
    let Some(dir) = std::env::var_os("IOT5_REPORT_DIR").map(std::path::PathBuf::from) else {
        return Json(json!({"verified": false}));
    };
    let read = async {
        let manifest_path = dir.join("manifest.json");
        let pdf_path = dir.join("laporan.pdf");
        if tokio::fs::metadata(&manifest_path).await.ok()?.len() > 65_536
            || tokio::fs::metadata(&pdf_path).await.ok()?.len() > 16 * 1024 * 1024
        {
            return None;
        }
        let manifest: Value =
            serde_json::from_slice(&tokio::fs::read(manifest_path).await.ok()?).ok()?;
        let pdf = tokio::fs::read(pdf_path).await.ok()?;
        let sha = hex::encode(Sha256::digest(&pdf));
        if !pdf.starts_with(b"%PDF-") || manifest["artifacts"]["laporan.pdf"].as_str()? != sha {
            return None;
        }
        let start = DateTime::parse_from_rfc3339(manifest["awal_utc"].as_str()?).ok()?;
        let end = DateTime::parse_from_rfc3339(manifest["akhir_utc"].as_str()?).ok()?;
        let mode = manifest["mode"].as_str()?;
        if start >= end || !matches!(mode, "replay" | "live") {
            return None;
        }
        Some(json!({"verified": true, "sha256": sha, "mode": mode, "from": start, "to": end}))
    }
    .await;
    Json(read.unwrap_or_else(|| json!({"verified": false})))
}
