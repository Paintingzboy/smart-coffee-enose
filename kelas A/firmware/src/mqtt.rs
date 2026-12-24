//! Koneksi MQTT ke ThingsBoard (Device MQTT API).
//!
//!   • Kirim  : v1/devices/me/telemetry          {"enose_hb": "<json>"} dst.
//!   • Terima : v1/devices/me/rpc/request/{id}   {"method":"enose_cmd","params":{...}}
//!
//! Login memakai access token device ThingsBoard sebagai username MQTT. Backend
//! Railway membaca telemetry ini dari ThingsBoard dan mengirim perintah lewat RPC.

use crate::config::*;
use crate::shared::ServerCommand;
use anyhow::{anyhow, bail, Result};
use esp_idf_svc::mqtt::client::{
    Details, EspMqttClient, EventPayload, LwtConfiguration, MqttClientConfiguration,
    MqttProtocolVersion, QoS,
};
use log::*;
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const TOPIC_TELEMETRY: &str = "v1/devices/me/telemetry";
const TOPIC_RPC_SUB: &str = "v1/devices/me/rpc/request/+";
const TOPIC_RPC_PREFIX: &str = "v1/devices/me/rpc/request/";
const RPC_METHOD: &str = "enose_cmd";

/// Kunci telemetry — harus sama dengan backend (tb_bridge.rs).
pub const KEY_HEARTBEAT: &str = "enose_hb";
pub const KEY_SAMPLES: &str = "enose_samples";
pub const KEY_EVENT: &str = "enose_event";
pub const KEY_READING: &str = "enose_reading";
pub const KEY_IOT5_INFERENCE: &str = "iot5_inference";

static CLOCK_SYNC: AtomicBool = AtomicBool::new(false);

pub fn set_clock_sync() {
    CLOCK_SYNC.store(true, Ordering::Relaxed);
}

pub fn utc_stamp() -> (String, bool) {
    use esp_idf_svc::sys::{gmtime_r, tm};
    let Ok(now) = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) else {
        return ("1970-01-01T00:00:00Z".into(), false);
    };
    let seconds = now.as_secs() as _;
    let mut output = std::mem::MaybeUninit::<tm>::uninit();
    // gmtime_r writes a complete struct when it returns a non-null pointer.
    let date = unsafe { gmtime_r(&seconds, output.as_mut_ptr()).as_ref() };
    match date {
        Some(t) => (
            format!(
                "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
                t.tm_year + 1900,
                t.tm_mon + 1,
                t.tm_mday,
                t.tm_hour,
                t.tm_min,
                t.tm_sec
            ),
            CLOCK_SYNC.load(Ordering::Relaxed),
        ),
        None => ("1970-01-01T00:00:00Z".into(), false),
    }
}

pub fn nonce() -> String {
    let mut bytes = [0u8; 16];
    // ESP-IDF supplies random bytes. The destination denotes the entire array.
    unsafe { esp_idf_svc::sys::esp_fill_random(bytes.as_mut_ptr().cast(), bytes.len()) };
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn state_payload(online: bool, reason: Option<&str>, uptime: u64) -> String {
    let (ts, ts_sync) = utc_stamp();
    let slot = crate::ota::slot_name(unsafe { esp_idf_svc::sys::esp_ota_get_running_partition() });
    json!({"schema_version":"1.0","device_id":DEVICE_ID,"msg_id":nonce(),"ts":ts,
        "ts_sync":ts_sync,"uptime_ms":uptime,"fw_version":FW_VERSION,
        "status":if online { "online" } else { "offline" },"alasan":reason.unwrap_or("boot"),
        "slot_aktif":slot,"mode":"live","synthetic":false})
    .to_string()
}

pub fn diagnostic_payload(
    uptime: u64,
    raw: Option<&crate::shared::LiveReading>,
    rssi: Option<i32>,
    counts: (u32, u32),
) -> String {
    let (ts, ts_sync) = utc_stamp();
    let mut message = json!({"schema_version":"1.0","device_id":DEVICE_ID,"msg_id":nonce(),"ts":ts,
        "ts_sync":ts_sync,"uptime_ms":uptime,"fw_version":FW_VERSION,"mode":"live","synthetic":false});
    if let Some(live) = raw {
        message["kanal"] = json!(["s00", "s01", "s02", "s03", "s04", "s05", "s06", "s07"]);
        message["nilai_satuan"] = json!("LSB");
        message["nilai_adc"] = json!(live.adc);
        message["resistansi_kohm"] = json!([null, null, null, null, null, null, null, null]);
        message["suhu_c"] = json!(live.temp_c);
        message["kelembapan_rh"] = json!(live.rh_pct);
    } else {
        message["heap_bebas_byte"] = json!(unsafe { esp_idf_svc::sys::esp_get_free_heap_size() });
        message["rssi_dbm"] = json!(rssi);
        message["reconnect_count"] = json!(counts.0);
        message["publish_gagal_count"] = json!(counts.1);
        message["reset_reason"] = json!(unsafe { esp_idf_svc::sys::esp_reset_reason() });
        message["slot_aktif"] = json!(crate::ota::slot_name(unsafe {
            esp_idf_svc::sys::esp_ota_get_running_partition()
        }));
    }
    message.to_string()
}

pub struct ContractPublisher {
    client: EspMqttClient<'static>,
    prefix: String,
    link: Arc<AtomicBool>,
    announced: bool,
}

impl ContractPublisher {
    pub fn optional() -> Result<Option<Self>> {
        let Some(url) = option_env!("IOT5_MQTT_URL").filter(|u| !u.is_empty()) else {
            return Ok(None);
        };
        let tenant =
            option_env!("IOT5_TENANT").ok_or_else(|| anyhow!("IOT5_TENANT belum diisi"))?;
        let slug = |s: &str| {
            !s.is_empty()
                && s.len() <= 64
                && s.bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        };
        if !url.starts_with("mqtts://") || !slug(tenant) || !slug(DEVICE_ID) {
            bail!("URL TLS atau identitas broker IoT5 tidak sah")
        }
        let username = option_env!("IOT5_MQTT_USERNAME")
            .filter(|s| !s.is_empty())
            .ok_or_else(|| anyhow!("IOT5_MQTT_USERNAME belum diisi"))?;
        let password = option_env!("IOT5_MQTT_PASSWORD")
            .filter(|s| !s.is_empty())
            .ok_or_else(|| anyhow!("IOT5_MQTT_PASSWORD belum diisi"))?;
        let prefix = format!("iot5/{tenant}/{DEVICE_ID}");
        let state = format!("{prefix}/state/online");
        let will = state_payload(false, Some("will"), 0);
        let config = MqttClientConfiguration {
            client_id: Some(DEVICE_ID),
            username: Some(username),
            password: Some(password),
            lwt: Some(LwtConfiguration {
                topic: &state,
                payload: will.as_bytes(),
                qos: QoS::AtLeastOnce,
                retain: true,
            }),
            keep_alive_interval: Some(Duration::from_secs(15)),
            crt_bundle_attach: Some(esp_idf_svc::sys::esp_crt_bundle_attach),
            ..Default::default()
        };
        let link = Arc::new(AtomicBool::new(false));
        let callback_link = link.clone();
        let client = EspMqttClient::new_cb(url, &config, move |event| match event.payload() {
            EventPayload::Connected(_) => callback_link.store(true, Ordering::Relaxed),
            EventPayload::Disconnected => callback_link.store(false, Ordering::Relaxed),
            _ => {}
        })?;
        Ok(Some(Self {
            client,
            prefix,
            link,
            announced: false,
        }))
    }

    pub fn poll(&mut self, uptime: u64) {
        if !self.link.load(Ordering::Relaxed) {
            self.announced = false;
            return;
        }
        if !self.announced {
            self.announced = self
                .publish(
                    "state/online",
                    &state_payload(true, None, uptime),
                    QoS::AtLeastOnce,
                    true,
                )
                .is_ok();
        }
    }

    pub fn publish(&mut self, suffix: &str, payload: &str, qos: QoS, retained: bool) -> Result<()> {
        if !self.link.load(Ordering::Relaxed) {
            bail!("Broker IoT5 belum tersambung")
        }
        self.client.publish(
            &format!("{}/{suffix}", self.prefix),
            qos,
            retained,
            payload.as_bytes(),
        )?;
        Ok(())
    }
}

pub fn replay_message(result: &crate::replay_d1::ReplayResult<'_>, uptime: u64, synthetic: bool) -> String {
    let (ts, ts_sync) = utc_stamp();
    json!({ "schema_version":"1.0", "device_id":DEVICE_ID, "msg_id":nonce(), "ts":ts,
        "ts_sync":ts_sync, "uptime_ms":uptime, "fw_version":FW_VERSION,
        "mode":"replay", "synthetic":synthetic, "model_id":"uci-d1-logreg-int8", "model_sha256":crate::model::MODEL_SHA256,
        "tugas":"klasifikasi", "label":result.label(), "label_idx":result.label_idx, "skor":result.scores,
        "nilai":null, "nilai_satuan":null, "latensi_inferensi_us":result.elapsed_us, "sumber_cuplikan":result.sample_id }).to_string()
}

#[derive(Default)]
struct Inner {
    connected: AtomicBool,
    need_subscribe: AtomicBool,
    /// ID pesan QoS 1 yang sudah di-PUBACK broker.
    acked: Mutex<VecDeque<u32>>,
    commands: Mutex<VecDeque<ServerCommand>>,
    ota_frames: Mutex<VecDeque<(bool, Value)>>,
    connections: std::sync::atomic::AtomicU32,
    publish_failures: std::sync::atomic::AtomicU32,
}

pub struct Mqtt {
    client: EspMqttClient<'static>,
    inner: Arc<Inner>,
}

impl Mqtt {
    pub fn new() -> Result<Self> {
        if TB_TOKEN.is_empty() {
            bail!("TB_TOKEN kosong — isi access token device ThingsBoard di config.rs");
        }
        let inner = Arc::new(Inner::default());
        let cb_inner = inner.clone();
        let conf = MqttClientConfiguration {
            protocol_version: Some(MqttProtocolVersion::V3_1_1),
            client_id: Some(DEVICE_ID),
            username: Some(TB_TOKEN),
            keep_alive_interval: Some(Duration::from_secs(30)),
            reconnect_timeout: Some(Duration::from_secs(5)),
            network_timeout: Duration::from_secs(15),
            buffer_size: 4096,
            out_buffer_size: 4096,
            task_stack: 8192,
            crt_bundle_attach: Some(esp_idf_svc::sys::esp_crt_bundle_attach),
            ..Default::default()
        };
        let client = EspMqttClient::new_cb(TB_MQTT_URL, &conf, move |ev| match ev.payload() {
            EventPayload::Connected(_) => {
                info!("MQTT tersambung ke {TB_MQTT_URL}");
                cb_inner.connected.store(true, Ordering::SeqCst);
                cb_inner.connections.fetch_add(1, Ordering::Relaxed);
                cb_inner.need_subscribe.store(true, Ordering::SeqCst);
            }
            EventPayload::Disconnected => {
                warn!("MQTT terputus — menyambung ulang otomatis");
                cb_inner.connected.store(false, Ordering::SeqCst);
            }
            EventPayload::Published(id) => {
                let mut a = cb_inner.acked.lock().unwrap();
                a.push_back(id);
                while a.len() > 64 {
                    a.pop_front();
                }
            }
            EventPayload::Received {
                topic,
                data,
                details,
                ..
            } => {
                if !matches!(details, Details::Complete) {
                    warn!("MQTT: pesan terpecah diabaikan ({} byte)", data.len());
                    return;
                }
                if topic
                    .map(|t| t.starts_with(TOPIC_RPC_PREFIX))
                    .unwrap_or(false)
                {
                    if let Ok(frame) = serde_json::from_slice::<Value>(data) {
                        let offer = match frame["method"].as_str() {
                            Some("iot5_ota_offer") => Some(true),
                            Some("iot5_ota_chunk") => Some(false),
                            _ => None,
                        };
                        if let Some(offer) = offer {
                            let mut queue = cb_inner.ota_frames.lock().unwrap();
                            if queue.len() < 32 {
                                queue.push_back((offer, frame["params"].clone()));
                            }
                            return;
                        }
                    }
                    match parse_rpc(data) {
                        Ok(cmd) => cb_inner.commands.lock().unwrap().push_back(cmd),
                        Err(e) => warn!("RPC tidak valid: {e:#}"),
                    }
                }
            }
            EventPayload::Error(e) => warn!("MQTT error: {e:?}"),
            _ => {}
        })?;
        Ok(Self { client, inner })
    }

    pub fn is_connected(&self) -> bool {
        self.inner.connected.load(Ordering::SeqCst)
    }

    pub fn diagnostics(&self) -> (u32, u32) {
        (
            self.inner
                .connections
                .load(Ordering::Relaxed)
                .saturating_sub(1),
            self.inner.publish_failures.load(Ordering::Relaxed),
        )
    }

    /// Dipanggil tiap putaran loop: berlangganan RPC setelah (re)connect.
    pub fn poll(&mut self) {
        if self.is_connected() && self.inner.need_subscribe.swap(false, Ordering::SeqCst) {
            if let Err(e) = self.client.subscribe(TOPIC_RPC_SUB, QoS::AtLeastOnce) {
                warn!("Subscribe RPC gagal: {e}");
                self.inner.need_subscribe.store(true, Ordering::SeqCst);
            }
        }
    }

    pub fn take_command(&self) -> Option<ServerCommand> {
        self.inner.commands.lock().unwrap().pop_front()
    }

    pub fn take_ota_frame(&self) -> Option<(bool, Value)> {
        self.inner.ota_frames.lock().unwrap().pop_front()
    }

    /// Publish telemetry `{key: body}` (QoS 1). Bila `wait`, tunggu PUBACK dari broker
    /// sehingga pemanggil boleh menghapus data dari antrean.
    pub fn send(&mut self, key: &str, body: &str, wait: bool) -> Result<()> {
        let sent = self.send_inner(key, body, wait);
        if sent.is_err() {
            self.inner.publish_failures.fetch_add(1, Ordering::Relaxed);
        }
        sent
    }

    fn send_inner(&mut self, key: &str, body: &str, wait: bool) -> Result<()> {
        if !self.is_connected() {
            bail!("MQTT belum tersambung");
        }
        let payload = json!({ key: body }).to_string();
        let id =
            self.client
                .publish(TOPIC_TELEMETRY, QoS::AtLeastOnce, false, payload.as_bytes())?;
        if !wait {
            return Ok(());
        }
        let t0 = Instant::now();
        while t0.elapsed() < Duration::from_secs(10) {
            if self.inner.acked.lock().unwrap().contains(&id) {
                return Ok(());
            }
            if !self.is_connected() {
                bail!("MQTT terputus sebelum PUBACK");
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        bail!("PUBACK tidak diterima dalam 10 detik")
    }

    pub fn send_raw(&mut self, body: &str) -> Result<()> {
        if !self.is_connected() {
            bail!("MQTT belum tersambung")
        }
        let payload = json!({ "iot5_raw": body }).to_string();
        self.client
            .publish(TOPIC_TELEMETRY, QoS::AtMostOnce, false, payload.as_bytes())?;
        Ok(())
    }
}

fn parse_rpc(data: &[u8]) -> Result<ServerCommand> {
    let v: Value = serde_json::from_slice(data)?;
    if v["method"].as_str() != Some(RPC_METHOD) {
        return Err(anyhow!("method tidak dikenal: {}", v["method"]));
    }
    Ok(serde_json::from_value(v["params"].clone())?)
}
