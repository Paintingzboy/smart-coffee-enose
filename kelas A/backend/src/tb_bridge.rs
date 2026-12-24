//! Jembatan ThingsBoard ↔ backend (komunikasi ESP32 lewat MQTT).
//!
//! ESP32 tidak memanggil backend langsung; semua lewat MQTT ThingsBoard:
//!   • ESP32 publish telemetry enose_hb / enose_samples / enose_event / enose_reading
//!     → dibaca di sini lewat WebSocket ThingsBoard → diproses sama seperti endpoint HTTP.
//!   • Perintah dashboard (pending_command) → RPC ThingsBoard "enose_cmd" → ESP32,
//!     dikirim ulang tiap 4 detik sampai id-nya muncul sebagai last_ack di heartbeat.
//!
//! Butuh TB_URL + TB_USERNAME + TB_PASSWORD (akun tenant ThingsBoard).

use crate::models::*;
use crate::routes::device;
use crate::state::{Shared, D1_RELAY_STATUS_WINDOW};
use anyhow::{anyhow, Context, Result};
use chrono::Utc;
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::RwLock;
use tokio_tungstenite::tungstenite::Message;

/// Kunci telemetry — harus sama dengan firmware (mqtt.rs).
const KEY_HEARTBEAT: &str = "enose_hb";
const KEY_SAMPLES: &str = "enose_samples";
const KEY_EVENT: &str = "enose_event";
const KEY_READING: &str = "enose_reading";
const KEY_D1_SOURCE: &str = "d1_source";
const KEY_D1_LINK: &str = "d1_link";
const D1_BLE_SOURCE: &str = "uci_replay_ble_android";
const D1_PHONE_TO_ESP_SOURCE: &str = "uci_replay_ble_phone_to_esp";
const KEY_D1_SAMPLE_ID: &str = "d1_sample_id";
const KEY_D1_LABEL: &str = "d1_label";
const KEY_D1_INFERENCE_US: &str = "d1_inference_us";
const KEY_IOT5: &str = "iot5_inference";
const LEGACY_KEYS: &str = "enose_hb,enose_samples,enose_event,enose_reading,d1_source,d1_link,d1_sample_id,d1_label,d1_inference_us";
const ALL_KEYS: &str = "enose_hb,enose_samples,enose_event,enose_reading,d1_source,d1_link,d1_sample_id,d1_label,d1_inference_us,iot5_inference,iot5_ota_status,iot5_ota_ack,iot5_state,iot5_raw,iot5_health,iot5_alarm";

const RPC_METHOD: &str = "enose_cmd";
const RPC_RESEND: Duration = Duration::from_secs(4);
/// Heartbeat lebih tua dari ini (mis. hasil mengejar riwayat) tidak dianggap tanda online.
const HB_MAX_AGE_MS: i64 = 15_000;
const RETRY_MAX: u32 = 20;

/// device_id firmware (DAQ01) → id device ThingsBoard.
type Routes = Arc<RwLock<HashMap<String, String>>>;

/// Pesan yang gagal diproses (mis. database sedang putus) — dicoba lagi berkala.
struct Retry {
    tb_id: String,
    key: String,
    value: String,
    attempts: u32,
    iot5_topic: Option<String>,
}

pub fn start(st: Shared) {
    if st.tb.is_none() {
        tracing::warn!("TB_URL belum diset — jembatan MQTT ThingsBoard nonaktif, ESP32 tidak akan terlihat");
        return;
    }
    let routes = Routes::default();
    tokio::spawn(telemetry_loop(st.clone(), routes.clone()));
    tokio::spawn(command_loop(st, routes));
}

fn now_ms() -> i64 {
    Utc::now().timestamp_millis()
}

// ─────────────────────────── ThingsBoard → backend ───────────────────────────

struct Ingest {
    st: Shared,
    routes: Routes,
    /// (id device TB, kunci) → ts terakhir yang sudah diproses (dedup + titik awal kejar riwayat).
    last_ts: HashMap<(String, String), i64>,
    start_ms: i64,
    retry: Vec<Retry>,
    iot5_tenant: Option<String>,
    tb_names: HashMap<String, String>,
}

async fn telemetry_loop(st: Shared, routes: Routes) {
    let iot5_tenant = std::env::var("IOT5_TENANT").ok().filter(|name| crate::iot5::slug(name)).or_else(|| Some("its-iot5".to_string()));
    let mut ing = Ingest {
        st, routes, last_ts: HashMap::new(), start_ms: now_ms(), retry: Vec::new(),
        iot5_tenant, tb_names: HashMap::new(),
    };
    let mut backoff = 2u64;
    loop {
        let t0 = Instant::now();
        match session(&mut ing).await {
            Ok(()) => tracing::warn!("WebSocket ThingsBoard ditutup — menyambung ulang"),
            Err(e) => tracing::error!("Jembatan MQTT ThingsBoard: {e:#}"),
        }
        if t0.elapsed() > Duration::from_secs(120) {
            backoff = 2;
        }
        tokio::time::sleep(Duration::from_secs(backoff)).await;
        backoff = (backoff * 2).min(60);
    }
}

async fn session(ing: &mut Ingest) -> Result<()> {
    let st = ing.st.clone();
    let tb = st.tb.as_ref().unwrap();
    let jwt = tb.fresh_jwt().await?;
    let devices = tb.list_devices().await.context("Gagal membaca daftar device ThingsBoard")?;
    if devices.is_empty() {
        return Err(anyhow!("belum ada device di ThingsBoard (buat device bernama DAQ01 dst.)"));
    }
    {
        let mut r = ing.routes.write().await;
        for (id, name) in &devices {
            r.entry(name.clone()).or_insert_with(|| id.clone());
        }
    }

    ing.tb_names = devices.iter().cloned().collect();
    let keys = if ing.iot5_tenant.is_some() { ALL_KEYS } else { LEGACY_KEYS };
    let (mut ws, _) = tokio_tungstenite::connect_async(tb.ws_url()).await.context("WebSocket ThingsBoard")?;
    let mut subs: HashMap<i64, String> = HashMap::new();
    let cmds: Vec<Value> = devices
        .iter()
        .enumerate()
        .map(|(i, (id, _))| {
            let cmd_id = i as i64 + 1;
            subs.insert(cmd_id, id.clone());
            json!({ "type": "TIMESERIES", "entityType": "DEVICE", "entityId": id,
                    "scope": "LATEST_TELEMETRY", "cmdId": cmd_id, "keys": keys })
        })
        .collect();
    ws.send(Message::Text(json!({ "authCmd": { "cmdId": 0, "token": jwt }, "cmds": cmds }).to_string().into()))
        .await?;
    let names: Vec<&str> = devices.iter().map(|(_, n)| n.as_str()).collect();
    tracing::info!("Jembatan MQTT: berlangganan telemetry ThingsBoard untuk {}", names.join(", "));

    // Kejar pesan yang masuk selama WebSocket putus (pesan WS baru tertahan di socket sementara itu).
    let now = now_ms();
    for (id, _) in &devices {
        let from = keys
            .split(',')
            .map(|k| ing.last_ts.get(&(id.clone(), k.to_string())).copied().unwrap_or(ing.start_ms))
            .min()
            .unwrap_or(ing.start_ms);
        if now - from > 1000 {
            match tb.history(id, keys, from + 1, now).await {
                Ok(items) => {
                    for (k, ts, v) in items {
                        ing.handle(id, &k, ts, v).await;
                    }
                }
                Err(e) => tracing::warn!("Gagal mengejar riwayat telemetry {id}: {e:#}"),
            }
        }
    }

    let known: HashSet<String> = devices.into_iter().map(|(id, _)| id).collect();
    let mut ping = tokio::time::interval(Duration::from_secs(30));
    let mut refresh = tokio::time::interval(Duration::from_secs(300));
    let mut retry = tokio::time::interval(Duration::from_secs(30));
    refresh.tick().await;
    retry.tick().await;
    loop {
        tokio::select! {
            msg = ws.next() => {
                let Some(msg) = msg else { return Ok(()) };
                match msg? {
                    Message::Text(t) => ing.on_ws_text(&t, &subs).await,
                    Message::Close(_) => return Ok(()),
                    _ => {}
                }
            }
            _ = ping.tick() => ws.send(Message::Ping(Vec::new().into())).await?,
            _ = retry.tick() => ing.run_retries().await,
            _ = refresh.tick() => {
                // Device baru ditambahkan di ThingsBoard → sambung ulang agar ikut berlangganan.
                if let Ok(list) = tb.list_devices().await {
                    if list.iter().any(|(id, _)| !known.contains(id)) {
                        tracing::info!("Device ThingsBoard baru terdeteksi — memperbarui langganan");
                        return Ok(());
                    }
                }
            }
        }
    }
}

impl Ingest {
    async fn on_ws_text(&mut self, text: &str, subs: &HashMap<i64, String>) {
        let Ok(v) = serde_json::from_str::<Value>(text) else { return };
        if v["errorCode"].as_i64().unwrap_or(0) != 0 {
            tracing::warn!("ThingsBoard WebSocket error: {}", v["errorMsg"]);
            return;
        }
        let Some(tb_id) = v["subscriptionId"].as_i64().and_then(|s| subs.get(&s)) else { return };
        let Some(data) = v["data"].as_object() else { return };
        let mut items: Vec<(String, i64, String)> = Vec::new();
        for (k, arr) in data {
            for p in arr.as_array().into_iter().flatten() {
                if let (Some(ts), Some(val)) = (p[0].as_i64(), p[1].as_str()) {
                    items.push((k.clone(), ts, val.to_string()));
                }
            }
        }
        items.sort_by_key(|x| x.1);
        for (k, ts, val) in items {
            self.handle(tb_id, &k, ts, val).await;
        }
    }

    async fn handle(&mut self, tb_id: &str, key: &str, ts: i64, value: String) {
        let slot = self.last_ts.entry((tb_id.to_string(), key.to_string())).or_insert(self.start_ms);
        if ts <= *slot {
            return; // sudah diproses / nilai lama saat berlangganan
        }
        *slot = ts;
        if key == KEY_D1_LINK {
            // Denyut gateway HP: ESP32 tersambung lewat BLE dan HP daring. "off" = BLE terputus.
            if let Some(at) = chrono::DateTime::from_timestamp_millis(ts) {
                let age = Utc::now() - at;
                let mut last_seen = self.st.d1_relay_last_seen.write().await;
                if value.trim_matches('"') == "off" {
                    *last_seen = None;
                } else if age >= chrono::TimeDelta::zero() && age < D1_RELAY_STATUS_WINDOW {
                    *last_seen = (*last_seen).max(Some(at));
                }
            }
            return;
        }
        if key == KEY_D1_SOURCE {
            if matches!(value.trim_matches('"'), D1_BLE_SOURCE | D1_PHONE_TO_ESP_SOURCE | "iot5_ble_android") {
                if let Some(at) = chrono::DateTime::from_timestamp_millis(ts) {
                    let age = Utc::now() - at;
                    if age >= chrono::TimeDelta::zero() && age < D1_RELAY_STATUS_WINDOW {
                        let mut last_seen = self.st.d1_relay_last_seen.write().await;
                        *last_seen = (*last_seen).max(Some(at));
                    }
                }
            }
            let mut latest = self.st.d1_relay_latest.write().await;
            let obj = latest.get_or_insert_with(|| json!({}));
            if let Some(map) = obj.as_object_mut() {
                map.insert("source".to_string(), serde_json::from_str::<Value>(&value).unwrap_or(json!(value)));
            }
            return;
        }
        if matches!(key, KEY_D1_SAMPLE_ID | KEY_D1_LABEL | KEY_D1_INFERENCE_US) {
            if let Some(at) = chrono::DateTime::from_timestamp_millis(ts) {
                let age = Utc::now() - at;
                if age >= chrono::TimeDelta::zero() && age < D1_RELAY_STATUS_WINDOW {
                    let mut last_seen = self.st.d1_relay_last_seen.write().await;
                    *last_seen = (*last_seen).max(Some(at));
                }
            }
            let mut latest = self.st.d1_relay_latest.write().await;
            let obj = latest.get_or_insert_with(|| json!({}));
            if let Some(map) = obj.as_object_mut() {
                let field = match key {
                    KEY_D1_SAMPLE_ID => "sample_id",
                    KEY_D1_LABEL => "label",
                    KEY_D1_INFERENCE_US => "inference_us",
                    _ => "",
                };
                if !field.is_empty() {
                    map.insert(field.to_string(), serde_json::from_str::<Value>(&value).unwrap_or(json!(value)));
                    map.insert(format!("ts_{field}"), json!(ts));
                }
            }
        }
        if matches!(key, KEY_D1_SAMPLE_ID | KEY_D1_LABEL | KEY_D1_INFERENCE_US) {
            self.ingest_d1_relay(tb_id, ts).await;
        }
        if key == KEY_HEARTBEAT && now_ms() - ts > HB_MAX_AGE_MS {
            return;
        }
        if key == "iot5_ota_ack" {
            if let Some(device) = self.tb_names.get(tb_id) {
                self.st.ota_campaigns.ack(device, &value);
            }
            return;
        }
        if let Some(kind) = match key { "iot5_ota_status" => Some("ota"), "iot5_state" => Some("state"),
            "iot5_raw" => Some("raw"), "iot5_health" => Some("health"), "iot5_alarm" => Some("alarm"), _ => None } {
            if let (Some(tenant), Some(device), Some(at)) = (&self.iot5_tenant, self.tb_names.get(tb_id), chrono::DateTime::from_timestamp_millis(ts)) {
                if let Err(error) = crate::iot5::device_event(&self.st, tenant, device, kind, value.as_bytes(), at).await {
                    tracing::warn!("Gagal menyimpan event IoT5 {kind}: {error:#}");
                }
            }
            return;
        }
        let iot5_topic = if key == KEY_IOT5 {
            let Some(tenant) = &self.iot5_tenant else { return };
            let Some(name) = self.tb_names.get(tb_id) else { return };
            let name: String = name.to_lowercase().chars().map(|c| if c.is_ascii_lowercase() || c.is_ascii_digit() { c } else { '-' }).collect();
            Some(format!("iot5/{tenant}/{name}/telemetry/inference"))
        } else {
            None
        };
        let value = match (&iot5_topic, serde_json::from_str::<Value>(&value)) {
            // device_id mengikuti nama device ThingsBoard yang sudah dinormalkan (slug), agar cocok dengan topik
            (Some(topic), Ok(mut v)) if v.is_object() => {
                v["device_id"] = json!(topic.split('/').nth(2).unwrap_or_default());
                v.to_string()
            }
            _ => value,
        };
        if let Err(e) = process(&self.st, &self.routes, tb_id, key, &value, iot5_topic.as_deref()).await {
            tracing::warn!("Telemetry {key} dari device TB {tb_id} gagal diproses (dicoba lagi): {e:#}");
            if key != KEY_HEARTBEAT {
                self.retry.push(Retry { tb_id: tb_id.into(), key: key.into(), value, attempts: 1, iot5_topic });
            }
        }
    }

    /// Hasil D1 dari relay HP (sample_id + label + inference_us) disimpan ke tabel inferensi IoT5.
    async fn ingest_d1_relay(&self, tb_id: &str, ts: i64) {
        const LABELS: [&str; 12] = ["ace-0.1","ace-0.1-eth-0.1","ace-0.1-eth-0.3","ace-0.1-eth-1","ace-0.3","ace-0.3-eth-0.1","ace-1","ace-1-eth-0.1","air","eth-0.1","eth-0.3","eth-1"];
        let (Some(tenant), Some(device), Some(at)) = (&self.iot5_tenant, self.tb_names.get(tb_id), chrono::DateTime::from_timestamp_millis(ts)) else { return };
        let device = &device.to_lowercase().chars().map(|c| if c.is_ascii_lowercase() || c.is_ascii_digit() { c } else { '-' }).collect::<String>(); // slug IoT5 hanya huruf kecil: DAQ01 -> daq01
        let latest = self.st.d1_relay_latest.read().await.clone().unwrap_or_default();
        let label = latest["label"].as_str().unwrap_or_default().to_string();
        let sample = latest["sample_id"].as_str().unwrap_or_default().to_string();
        let us = latest["inference_us"].as_u64().or_else(|| latest["inference_us"].as_str().and_then(|v| v.parse().ok()));
        let (Some(idx), Some(us)) = (LABELS.iter().position(|l| *l == label), us) else { return };
        tracing::info!("Relay D1: sample={sample} label={label} us={us} ts_ok={}", ["ts_sample_id", "ts_label", "ts_inference_us"].iter().all(|k| latest[*k].as_i64() == Some(ts)));
        if sample.is_empty() || !["ts_sample_id", "ts_label", "ts_inference_us"].iter().all(|k| latest[*k].as_i64() == Some(ts)) { return; }
        // Skor tidak dikirim HP; one-hot hanya penanda kelas terpilih, bukan keyakinan model.
        let skor: Vec<f64> = (0..LABELS.len()).map(|i| if i == idx { 1.0 } else { 0.0 }).collect();
        let payload = json!({
            "schema_version": "1.0", "device_id": device, "msg_id": format!("relay-{ts}-{sample}"),
            "ts": at.to_rfc3339_opts(chrono::SecondsFormat::Millis, true), "ts_sync": true, "uptime_ms": 0,
            "fw_version": "d1-ble-relay", "mode": "replay", "synthetic": false,
            "model_id": "uci-d1-logreg-int8",
            "model_sha256": "3caf7e6197be94c248b560e913bdd53779d122d60eab428aac263aa2e7f7ba8a",
            "tugas": "klasifikasi", "label": label, "label_idx": idx, "skor": skor,
            "nilai": null, "nilai_satuan": null, "latensi_inferensi_us": us,
            "sumber_cuplikan": format!("D1:{sample}")
        });
        let topic = format!("iot5/{tenant}/{device}/telemetry/inference");
        if let Err(e) = crate::iot5::ingest(&self.st, &topic, payload.to_string().as_bytes()).await {
            tracing::warn!("Hasil relay D1 gagal disimpan: {e:#}");
        }
    }

    async fn run_retries(&mut self) {
        for mut r in std::mem::take(&mut self.retry) {
            match process(&self.st, &self.routes, &r.tb_id, &r.key, &r.value, r.iot5_topic.as_deref()).await {
                Ok(()) => tracing::info!("Telemetry {} tertunda berhasil diproses", r.key),
                Err(e) if r.attempts >= RETRY_MAX => {
                    tracing::error!("Telemetry {} dibuang setelah {} percobaan: {e:#}", r.key, r.attempts)
                }
                Err(_) => {
                    r.attempts += 1;
                    self.retry.push(r);
                }
            }
        }
    }
}

async fn process(st: &Shared, routes: &Routes, tb_id: &str, key: &str, value: &str, iot5_topic: Option<&str>) -> Result<()> {
    if let Some(topic) = iot5_topic {
        crate::iot5::ingest(st, topic, value.as_bytes()).await?;
        return Ok(());
    }
    let api = |e: crate::error::ApiError| anyhow!("{} {}", e.status, e.message);
    match key {
        KEY_HEARTBEAT => {
            let hb: Heartbeat = serde_json::from_str(value)?;
            routes.write().await.insert(hb.device_id.clone(), tb_id.to_string());
            device::process_heartbeat(st, hb).await.map_err(api)?;
        }
        KEY_SAMPLES => {
            device::process_samples(st, serde_json::from_str(value)?).await.map_err(api)?;
        }
        KEY_EVENT => {
            device::process_event(st, serde_json::from_str(value)?).await.map_err(api)?;
        }
        KEY_READING => {
            device::process_reading(st, serde_json::from_str(value)?).await.map_err(api)?;
        }
        _ => {}
    }
    Ok(())
}

// ─────────────────────────── backend → ESP32 (RPC) ───────────────────────────

async fn command_loop(st: Shared, routes: Routes) {
    let mut sent: HashMap<String, (u64, Instant)> = HashMap::new();
    let mut tick = tokio::time::interval(Duration::from_secs(1));
    loop {
        tick.tick().await;
        let pending: Vec<(String, Command)> = st
            .devices
            .read()
            .await
            .iter()
            .filter(|(_, d)| d.online())
            .filter_map(|(k, d)| d.pending_command.clone().map(|c| (k.clone(), c)))
            .collect();
        sent.retain(|dev, _| pending.iter().any(|(d, _)| d == dev));
        for (dev, cmd) in pending {
            if let Some((id, at)) = sent.get(&dev) {
                if *id == cmd.id && at.elapsed() < RPC_RESEND {
                    continue;
                }
            }
            let Some(tb_id) = routes.read().await.get(&dev).cloned() else {
                tracing::warn!("Perintah untuk {dev} tertahan: device ThingsBoard-nya belum diketahui");
                continue;
            };
            let first = sent.get(&dev).map(|(id, _)| *id != cmd.id).unwrap_or(true);
            sent.insert(dev.clone(), (cmd.id, Instant::now()));
            let st = st.clone();
            tokio::spawn(async move {
                let params = serde_json::to_value(&cmd).unwrap_or_default();
                match st.tb.as_ref().unwrap().send_rpc(&tb_id, RPC_METHOD, params).await {
                    Ok(()) if first => tracing::info!("RPC '{}' (id {}) dikirim ke {dev}", cmd.kind, cmd.id),
                    Ok(()) => {}
                    Err(e) => tracing::warn!("RPC '{}' ke {dev} gagal (dicoba lagi): {e:#}", cmd.kind),
                }
            });
        }
    }
}
