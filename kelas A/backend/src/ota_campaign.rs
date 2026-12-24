//! Server-side OTA v1.0 offer and acknowledged chunk delivery via ThingsBoard RPC.
use crate::{
    error::{ApiError, ApiResult},
    routes::require_operator,
    state::Shared,
};
use axum::{
    extract::{Multipart, State},
    http::HeaderMap,
    Json,
};
use base64::{engine::general_purpose::STANDARD, Engine};
use chrono::Utc;
use rand::{rngs::OsRng, RngCore};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::sync::watch;

const CHUNK: usize = 2048;
const LIMIT: Duration = Duration::from_secs(600);
const WAIT_ACK: Duration = Duration::from_secs(5);
type Sender = watch::Sender<Option<Ack>>;

#[derive(Default, Clone)]
pub struct Campaigns(Arc<Mutex<HashMap<(String, String), Sender>>>);

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Ack {
    campaign_id: String,
    seq: usize,
    diterima: bool,
    chunk_hash_cocok: bool,
}

struct Lease {
    owner: Campaigns,
    key: (String, String),
}

impl Drop for Lease {
    fn drop(&mut self) {
        self.owner.0.lock().unwrap().remove(&self.key);
    }
}

impl Campaigns {
    fn open(&self, device: &str, id: &str) -> ApiResult<(Lease, watch::Receiver<Option<Ack>>)> {
        let mut entries = self.0.lock().unwrap();
        if entries.keys().any(|(active, _)| active == device) {
            return Err(ApiError::bad_request(
                "Perangkat masih memiliki kampanye OTA yang berjalan",
            ));
        }
        if entries.len() >= 4 {
            return Err(ApiError::unavailable("Antrean kampanye sedang penuh"));
        }
        let (tx, rx) = watch::channel(None);
        let key = (device.into(), id.into());
        entries.insert(key.clone(), tx);
        Ok((
            Lease {
                owner: self.clone(),
                key,
            },
            rx,
        ))
    }

    pub fn ack(&self, device: &str, body: &str) {
        if let Ok(ack) = serde_json::from_str::<Ack>(body) {
            let key = (device.into(), ack.campaign_id.clone());
            if let Some(tx) = self.0.lock().unwrap().get(&key) {
                tx.send_replace(Some(ack));
            }
        }
    }
}

struct Transfer {
    id: String,
    device: String,
    tb_id: String,
    target: String,
    running: String,
    checksum: String,
    bytes: Vec<u8>,
}

pub async fn start(
    State(st): State<Shared>,
    headers: HeaderMap,
    mut form: Multipart,
) -> ApiResult<Json<Value>> {
    require_operator(&headers, &st)?;
    if std::env::var("IOT5_TENANT")
        .ok()
        .as_deref()
        .is_none_or(|t| !crate::iot5::slug(t))
    {
        return Err(ApiError::unavailable("Set IOT5_TENANT untuk ACK OTA v1.0"));
    }
    let tb = st
        .tb
        .as_ref()
        .ok_or_else(|| ApiError::unavailable("ThingsBoard belum aktif"))?;
    let (mut device, mut version, mut sha, mut image) =
        (String::new(), String::new(), String::new(), None);
    while let Some(field) = form
        .next_field()
        .await
        .map_err(|e| ApiError::bad_request(e.to_string()))?
    {
        match field.name().unwrap_or("") {
            "device_id" => device = field.text().await.unwrap_or_default().trim().into(),
            "version" => version = field.text().await.unwrap_or_default().trim().into(),
            "sha256" => {
                sha = field
                    .text()
                    .await
                    .unwrap_or_default()
                    .trim()
                    .to_ascii_lowercase()
            }
            "file" => {
                image = Some(
                    field
                        .bytes()
                        .await
                        .map_err(|e| ApiError::bad_request(e.to_string()))?
                        .to_vec(),
                )
            }
            _ => {}
        }
    }
    let bad = |message: &str| ApiError::bad_request(message);
    let code =
        version_code(&version).ok_or_else(|| bad("Versi numerik major.minor.patch wajib diisi"))?;
    if !crate::iot5::slug(&device) {
        return Err(bad(
            "ID perangkat OTA memakai huruf kecil, angka dan tanda hubung",
        ));
    }
    let bytes = image.ok_or_else(|| bad("Paket firmware wajib dipilih"))?;
    if !(1024..=0x1f0000).contains(&bytes.len()) || bytes.first() != Some(&0xe9) {
        return Err(bad("Ukuran atau magic byte paket firmware ESP32 tidak sah"));
    }
    if sha != hex::encode(Sha256::digest(&bytes)) {
        return Err(bad("SHA-256 firmware tidak cocok"));
    }
    let running = st
        .devices
        .read()
        .await
        .get(&device)
        .filter(|d| d.online())
        .and_then(|d| d.hb.fw_version.clone())
        .ok_or_else(|| bad("Firmware Wi-Fi perangkat belum mengirim heartbeat"))?;
    if version_code(&running).is_none_or(|current| code <= current) {
        return Err(bad("Versi sasaran harus lebih baru"));
    }
    let registered = tb.find_device(&device).await?;
    let mut random = [0u8; 8];
    OsRng.fill_bytes(&mut random);
    let id = format!("ota-{}", hex::encode(random));
    let (lease, ack) = st.ota_campaigns.open(&device, &id)?;
    let task = Transfer {
        id: id.clone(),
        device,
        tb_id: registered.id,
        target: version,
        running,
        checksum: sha,
        bytes,
    };
    tokio::spawn(transfer(st, task, code, lease, ack));
    Ok(Json(json!({"campaign_id": id, "state": "OFFERED"})))
}

fn version_code(version: &str) -> Option<u64> {
    if version.len() > 32
        || !version
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-'))
    {
        return None;
    }
    let mut parts = version.split('-').next()?.split('.');
    let (a, b, c): (u32, u16, u16) = (
        parts.next()?.parse().ok()?,
        parts.next()?.parse().ok()?,
        parts.next()?.parse().ok()?,
    );
    (parts.next().is_none() && b < 1000 && c < 1000)
        .then_some(u64::from(a) * 1_000_000 + u64::from(b) * 1_000 + u64::from(c))
}

async fn transfer(
    st: Shared,
    job: Transfer,
    code: u64,
    _lease: Lease,
    mut ack: watch::Receiver<Option<Ack>>,
) {
    let Some(tb) = st.tb.as_ref() else { return };
    let total = job.bytes.len().div_ceil(CHUNK);
    let offer = json!({"schema_version":"1.0","campaign_id":job.id,"device_id":job.device,
        "ts": Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string(), "fw_version":job.target,
        "fw_version_code":code,"fw_sha256":job.checksum,"fw_size_byte":job.bytes.len(),
        "chunk_size_byte":CHUNK,"chunk_count":total,"chunk_encoding":"base64",
        "min_fw_version_code":0,"allow_downgrade":false,"timeout_unduh_s":LIMIT.as_secs(),"timeout_self_test_s":75});
    let mut delivered = 0;
    let mut failure = None;
    record(&st, &job, total, 0, "OFFERED", None).await;
    let timeout = tokio::time::timeout(LIMIT, async {
        tb.send_rpc(&job.tb_id, "iot5_ota_offer", offer).await?;
        // The slot erase may take longer than one chunk interval.
        tokio::time::sleep(Duration::from_secs(2)).await;
        for (seq, bytes) in job.bytes.chunks(CHUNK).enumerate() {
            let frame = json!({"schema_version":"1.0","campaign_id":job.id,"device_id":job.device,
                "seq":seq,"total":total,"data":STANDARD.encode(bytes),"chunk_sha256":hex::encode(Sha256::digest(bytes))});
            let mut done = false;
            for _ in 0..3 {
                if tb.send_rpc(&job.tb_id, "iot5_ota_chunk", frame.clone()).await.is_ok() {
                    let outcome = tokio::time::timeout(WAIT_ACK, ack.wait_for(|message|
                        message.as_ref().is_some_and(|reply| reply.seq == seq))).await;
                    if let Ok(Ok(value)) = outcome {
                        let reply = value.as_ref().expect("matching ACK");
                        if !reply.diterima || !reply.chunk_hash_cocok {
                            failure = Some(if reply.chunk_hash_cocok { "tulis_flash_gagal" } else { "hash_tidak_cocok" });
                            anyhow::bail!("Chunk ditolak perangkat");
                        }
                        done = true;
                        break;
                    }
                }
                tokio::time::sleep(Duration::from_millis(250)).await;
            }
            anyhow::ensure!(done, "Perangkat tidak mengonfirmasi chunk OTA");
            delivered += 1;
            tokio::time::sleep(Duration::from_millis(80)).await;
        }
        Ok::<(), anyhow::Error>(())
    }).await;
    if !matches!(timeout, Ok(Ok(()))) {
        tracing::warn!("Kampanye {} gagal pada {delivered}/{total}", job.id);
        record(
            &st,
            &job,
            total,
            delivered,
            "FAILED",
            Some(failure.unwrap_or("unduh_tidak_lengkap")),
        )
        .await;
    }
}

async fn record(
    st: &Shared,
    job: &Transfer,
    total: usize,
    done: usize,
    state: &str,
    reason: Option<&str>,
) {
    let msg_id = format!("server-{}-{state}", job.id);
    let value = json!({"schema_version":"1.0","campaign_id":job.id,"device_id":job.device,
        "msg_id":msg_id,"state":state,"chunk_total":total,"chunk_diterima":done,
        "fw_version_berjalan":job.running, "fw_version_sasaran":job.target,
        "alasan":reason,"synthetic":false,"origin":"server"});
    if let Err(error) = st
        .store
        .save_iot5_event(&job.device, &msg_id, "ota", Utc::now(), &value)
        .await
    {
        tracing::error!("Tidak dapat menyimpan kejadian server OTA: {error:#}");
    }
}
