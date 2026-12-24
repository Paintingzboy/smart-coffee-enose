//! Klien MQTT ke broker yang sama dengan backend Kelas C (default broker.emqx.io:1883).
//!
//!   • Kirim  : MQTT_TOPIC (coffee/telemetry)            ← JSON TelemetryPayload hasil sesi
//!   • Terima : MQTT_COMMAND_PREFIX/<DEVICE_ID>           ← perintah dashboard (zero_baseline, …)

use crate::config::*;
use crate::shared::ServerCommand;
use anyhow::{bail, Result};
use esp_idf_svc::mqtt::client::{
    Details, EspMqttClient, EventPayload, MqttClientConfiguration, MqttProtocolVersion, QoS,
};
use log::*;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Default)]
struct Inner {
    connected: AtomicBool,
    need_subscribe: AtomicBool,
    /// ID pesan QoS 1 yang sudah di-PUBACK broker.
    acked: Mutex<VecDeque<u32>>,
    commands: Mutex<VecDeque<ServerCommand>>,
}

pub struct Mqtt {
    client: EspMqttClient<'static>,
    inner: Arc<Inner>,
    command_topic: String,
}

impl Mqtt {
    pub fn new() -> Result<Self> {
        let inner = Arc::new(Inner::default());
        let cb_inner = inner.clone();
        // Broker publik dipakai banyak orang → client id harus unik.
        let client_id: &'static str = Box::leak(format!("{DEVICE_ID}-enose-kelas-c").into_boxed_str());
        let conf = MqttClientConfiguration {
            protocol_version: Some(MqttProtocolVersion::V3_1_1),
            client_id: Some(client_id),
            username: (!MQTT_USERNAME.is_empty()).then_some(MQTT_USERNAME),
            password: (!MQTT_PASSWORD.is_empty()).then_some(MQTT_PASSWORD),
            keep_alive_interval: Some(Duration::from_secs(30)),
            reconnect_timeout: Some(Duration::from_secs(5)),
            network_timeout: Duration::from_secs(15),
            buffer_size: 4096,
            out_buffer_size: 4096,
            task_stack: 8192,
            // Hanya dipakai bila MQTT_URL diganti ke mqtts://
            crt_bundle_attach: Some(esp_idf_svc::sys::esp_crt_bundle_attach),
            ..Default::default()
        };
        let client = EspMqttClient::new_cb(MQTT_URL, &conf, move |ev| match ev.payload() {
            EventPayload::Connected(_) => {
                info!("MQTT tersambung ke {MQTT_URL}");
                cb_inner.connected.store(true, Ordering::SeqCst);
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
            EventPayload::Received { data, details, .. } => {
                if !matches!(details, Details::Complete) {
                    warn!("MQTT: pesan terpecah diabaikan ({} byte)", data.len());
                    return;
                }
                match serde_json::from_slice::<ServerCommand>(data) {
                    Ok(cmd) => cb_inner.commands.lock().unwrap().push_back(cmd),
                    Err(e) => warn!("Perintah MQTT tidak valid: {e}"),
                }
            }
            EventPayload::Error(e) => warn!("MQTT error: {e:?}"),
            _ => {}
        })?;
        Ok(Self { client, inner, command_topic: format!("{MQTT_COMMAND_PREFIX}/{DEVICE_ID}") })
    }

    pub fn is_connected(&self) -> bool {
        self.inner.connected.load(Ordering::SeqCst)
    }

    /// Dipanggil tiap putaran loop: berlangganan topik perintah setelah (re)connect.
    pub fn poll(&mut self) {
        if self.is_connected() && self.inner.need_subscribe.swap(false, Ordering::SeqCst) {
            match self.client.subscribe(&self.command_topic, QoS::AtLeastOnce) {
                Ok(_) => info!("MQTT: berlangganan perintah di '{}'", self.command_topic),
                Err(e) => {
                    warn!("Subscribe perintah gagal: {e}");
                    self.inner.need_subscribe.store(true, Ordering::SeqCst);
                }
            }
        }
    }

    pub fn take_command(&self) -> Option<ServerCommand> {
        self.inner.commands.lock().unwrap().pop_front()
    }

    /// Publish JSON ke MQTT_TOPIC (QoS 1) dan tunggu PUBACK broker.
    pub fn publish_telemetry(&mut self, body: &str) -> Result<()> {
        if !self.is_connected() {
            bail!("MQTT belum tersambung");
        }
        let id = self.client.publish(MQTT_TOPIC, QoS::AtLeastOnce, false, body.as_bytes())?;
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
}
