//! Validation and ingestion for the collaborative assignment's inference messages.

use crate::{error::ApiError, routes, state::Shared};
use axum::{
    body::Bytes,
    extract::State,
    http::{HeaderMap, StatusCode},
    Json,
};
use chrono::{DateTime, Utc};
use serde::Serialize;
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
    let c = &st.iot5_counts;
    let (accepted, rejected, duplicates, storage_errors) = (
        c.accepted.load(Relaxed),
        c.rejected.load(Relaxed),
        c.duplicates.load(Relaxed),
        c.storage_errors.load(Relaxed),
    );
    let (stored, dead_letters) = st.store.iot5_totals().await?;
    Ok(Json(json!({
        "received": accepted + rejected + duplicates + storage_errors,
        "accepted": accepted, "rejected": rejected, "duplicates": duplicates,
        "storage_errors": storage_errors, "stored": stored, "dead_letters": dead_letters,
        "counter_scope": "process"
    })))
}
