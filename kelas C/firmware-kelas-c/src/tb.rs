//! Koneksi MQTT ke ThingsBoard Cloud — khusus OTA firmware (tanpa HTTP).
//!
//!   • Atribut firmware : publish  v1/devices/me/attributes/request/<id>  {"sharedKeys":"fw_title,…"}
//!                        terima   v1/devices/me/attributes/response/<id> {"shared":{…}}
//!                        dorongan v1/devices/me/attributes               {"fw_title":…} saat paket di-assign
//!   • Unduh firmware   : publish  v2/fw/request/<rid>/chunk/<n>  (payload = ukuran potongan, byte)
//!                        terima   v2/fw/response/<rid>/chunk/<n> (isi biner potongan ke-n)
//!   • Status OTA       : publish  v1/devices/me/telemetry {"fw_state":…, "current_fw_version":…}
//!
//! Login memakai access token device ThingsBoard (TB_TOKEN) sebagai username MQTT.

use crate::config::*;
use anyhow::{bail, Result};
use esp_idf_svc::mqtt::client::{
    Details, EspMqttClient, EventPayload, MqttClientConfiguration, MqttProtocolVersion, QoS,
};
use log::*;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const TOPIC_ATTR: &str = "v1/devices/me/attributes";
const TOPIC_ATTR_RESP: &str = "v1/devices/me/attributes/response/+";
const TOPIC_FW_RESP: &str = "v2/fw/response/+/chunk/+";
const TOPIC_TELEMETRY: &str = "v1/devices/me/telemetry";
pub const FW_KEYS: &str = "fw_title,fw_version,fw_size,fw_checksum,fw_checksum_algorithm";

#[derive(Default)]
struct Inner {
    connected: AtomicBool,
    need_subscribe: AtomicBool,
    /// Paket firmware baru di-assign (dorongan atribut) → periksa OTA segera.
    fw_pushed: AtomicBool,
    /// Balasan permintaan atribut terakhir: (id permintaan, isi "shared").
    attr_resp: Mutex<Option<(u32, Value)>>,
    /// Potongan firmware terakhir: (request id, indeks potongan, isi).
    chunk: Mutex<Option<(u32, u32, Vec<u8>)>>,
}

pub struct Tb {
    client: EspMqttClient<'static>,
    inner: Arc<Inner>,
    next_req: AtomicU32,
}

/// Info paket firmware dari shared attributes ThingsBoard.
pub struct FwInfo {
    pub title: String,
    pub version: String,
    pub size: u64,
    pub checksum: String,
    pub algo: String,
}

fn last_two_numbers(topic: &str) -> Option<(u32, u32)> {
    // "v2/fw/response/<rid>/chunk/<n>"
    let parts: Vec<&str> = topic.split('/').collect();
    match parts.as_slice() {
        [_, _, _, rid, _, n] => Some((rid.parse().ok()?, n.parse().ok()?)),
        _ => None,
    }
}

impl Tb {
    pub fn new() -> Result<Self> {
        if TB_TOKEN.is_empty() {
            bail!("TB_TOKEN kosong — OTA ThingsBoard nonaktif (build dengan $env:TB_TOKEN=\"<token device>\")");
        }
        let inner = Arc::new(Inner::default());
        let cb = inner.clone();
        let client_id: &'static str = Box::leak(format!("{DEVICE_ID}-ota").into_boxed_str());
        let conf = MqttClientConfiguration {
            protocol_version: Some(MqttProtocolVersion::V3_1_1),
            client_id: Some(client_id),
            username: Some(TB_TOKEN),
            keep_alive_interval: Some(Duration::from_secs(30)),
            reconnect_timeout: Some(Duration::from_secs(10)),
            network_timeout: Duration::from_secs(20),
            // Potongan firmware OTA_CHUNK byte + topik harus muat di satu buffer (tidak terpecah).
            buffer_size: OTA_CHUNK as usize + 1024,
            out_buffer_size: 1024,
            task_stack: 8192,
            crt_bundle_attach: Some(esp_idf_svc::sys::esp_crt_bundle_attach),
            ..Default::default()
        };
        let client = EspMqttClient::new_cb(TB_MQTT_URL, &conf, move |ev| match ev.payload() {
            EventPayload::Connected(_) => {
                info!("ThingsBoard MQTT tersambung ({TB_MQTT_URL})");
                cb.connected.store(true, Ordering::SeqCst);
                cb.need_subscribe.store(true, Ordering::SeqCst);
            }
            EventPayload::Disconnected => {
                warn!("ThingsBoard MQTT terputus — menyambung ulang otomatis");
                cb.connected.store(false, Ordering::SeqCst);
            }
            EventPayload::Received { topic, data, details, .. } => {
                if !matches!(details, Details::Complete) {
                    warn!("ThingsBoard: pesan terpecah diabaikan ({} byte)", data.len());
                    return;
                }
                let Some(topic) = topic else { return };
                if topic.starts_with("v2/fw/response/") {
                    if let Some((rid, n)) = last_two_numbers(topic) {
                        *cb.chunk.lock().unwrap() = Some((rid, n, data.to_vec()));
                    }
                } else if let Some(id) = topic.strip_prefix("v1/devices/me/attributes/response/") {
                    if let (Ok(id), Ok(v)) = (id.parse::<u32>(), serde_json::from_slice::<Value>(data)) {
                        *cb.attr_resp.lock().unwrap() = Some((id, v["shared"].clone()));
                    }
                } else if topic == TOPIC_ATTR {
                    if let Ok(v) = serde_json::from_slice::<Value>(data) {
                        if v.get("fw_version").is_some() || v.get("fw_title").is_some() {
                            info!("ThingsBoard: paket firmware baru di-assign");
                            cb.fw_pushed.store(true, Ordering::SeqCst);
                        }
                    }
                }
            }
            EventPayload::Error(e) => warn!("ThingsBoard MQTT error: {e:?}"),
            _ => {}
        })?;
        Ok(Self { client, inner, next_req: AtomicU32::new(1) })
    }

    pub fn is_connected(&self) -> bool {
        self.inner.connected.load(Ordering::SeqCst)
    }

    /// Dipanggil tiap putaran loop: berlangganan topik setelah (re)connect.
    pub fn poll(&mut self) {
        if self.is_connected() && self.inner.need_subscribe.swap(false, Ordering::SeqCst) {
            for t in [TOPIC_ATTR, TOPIC_ATTR_RESP, TOPIC_FW_RESP] {
                if let Err(e) = self.client.subscribe(t, QoS::AtLeastOnce) {
                    warn!("ThingsBoard subscribe '{t}' gagal: {e}");
                    self.inner.need_subscribe.store(true, Ordering::SeqCst);
                }
            }
        }
    }

    pub fn take_fw_pushed(&self) -> bool {
        self.inner.fw_pushed.swap(false, Ordering::SeqCst)
    }

    /// Kirim telemetry ke ThingsBoard (status OTA). Tidak menunggu PUBACK.
    pub fn telemetry(&mut self, v: Value) {
        if !self.is_connected() {
            return;
        }
        if let Err(e) = self.client.publish(TOPIC_TELEMETRY, QoS::AtLeastOnce, false, v.to_string().as_bytes()) {
            warn!("Telemetry ThingsBoard gagal: {e}");
        }
    }

    /// Minta shared attributes firmware. None = belum ada paket di-assign ke device ini.
    pub fn fw_info(&mut self) -> Result<Option<FwInfo>> {
        if !self.is_connected() {
            bail!("ThingsBoard MQTT belum tersambung");
        }
        let id = self.next_req.fetch_add(1, Ordering::SeqCst);
        *self.inner.attr_resp.lock().unwrap() = None;
        let req = json!({ "sharedKeys": FW_KEYS }).to_string();
        self.client.publish(&format!("v1/devices/me/attributes/request/{id}"), QoS::AtLeastOnce, false, req.as_bytes())?;
        let t0 = Instant::now();
        let sh = loop {
            if let Some((rid, v)) = self.inner.attr_resp.lock().unwrap().take() {
                if rid == id {
                    break v;
                }
            }
            if t0.elapsed() > Duration::from_secs(10) {
                bail!("ThingsBoard tidak membalas permintaan atribut");
            }
            std::thread::sleep(Duration::from_millis(50));
        };
        let (Some(title), Some(version)) = (sh["fw_title"].as_str(), sh["fw_version"].as_str()) else {
            return Ok(None);
        };
        Ok(Some(FwInfo {
            title: title.into(),
            version: version.into(),
            size: sh["fw_size"].as_u64().unwrap_or(0),
            checksum: sh["fw_checksum"].as_str().unwrap_or("").to_lowercase(),
            algo: sh["fw_checksum_algorithm"].as_str().unwrap_or("SHA256").into(),
        }))
    }

    /// Unduh satu potongan firmware (diulang 3× bila tidak ada balasan).
    pub fn fetch_chunk(&mut self, rid: u32, n: u32) -> Result<Vec<u8>> {
        for attempt in 1..=3 {
            if !self.is_connected() {
                bail!("ThingsBoard MQTT terputus saat mengunduh");
            }
            *self.inner.chunk.lock().unwrap() = None;
            let size = OTA_CHUNK.to_string();
            self.client.publish(&format!("v2/fw/request/{rid}/chunk/{n}"), QoS::AtLeastOnce, false, size.as_bytes())?;
            let t0 = Instant::now();
            while t0.elapsed() < Duration::from_secs(10) {
                if let Some((r, i, data)) = self.inner.chunk.lock().unwrap().take() {
                    if r == rid && i == n {
                        return Ok(data);
                    }
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            warn!("OTA: potongan {n} tidak dibalas (percobaan {attempt}/3)");
        }
        bail!("potongan firmware {n} gagal diunduh")
    }

    pub fn new_request_id(&self) -> u32 {
        self.next_req.fetch_add(1, Ordering::SeqCst)
    }
}
