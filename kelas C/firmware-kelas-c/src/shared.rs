//! State bersama antar-thread dan pesan antar-thread.

use serde::{Deserialize, Serialize};
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum DevState {
    Booting,
    WarmingUp,
    Idle,
    Recording,
    Uploading,
    Ota,
}

impl DevState {
    pub fn as_str(self) -> &'static str {
        match self {
            DevState::Booting => "booting",
            DevState::WarmingUp => "warming_up",
            DevState::Idle => "idle",
            DevState::Recording => "recording",
            DevState::Uploading => "uploading",
            DevState::Ota => "ota",
        }
    }
}

#[derive(Clone, Default, Serialize)]
pub struct SensorStatus {
    pub ads_a: bool,
    pub ads_b: bool,
    pub dht: bool,
}

#[derive(Clone, Serialize)]
pub struct LiveReading {
    pub v: [Option<f32>; 8],
    pub temp_c: Option<f32>,
    pub rh_pct: Option<f32>,
}

pub struct Shared {
    pub state: DevState,
    pub warmup_remaining_s: u32,
    pub measurement_id: Option<String>,
    pub samples_done: u32,
    pub samples_total: u32,
    pub sensors: SensorStatus,
    pub live: Option<LiveReading>,
    pub last_error: Option<String>,
    /// Peristiwa terakhir (mulai/selesai/gagal sesi) — ditampilkan lewat heartbeat.
    pub last_event: Option<String>,
    pub ota_state: String,
    pub ota_progress: f32,
    pub ota_message: Option<String>,
    pub sample_period_ms: u32,
    pub model_ready: bool,
    pub pending_uploads: u32,
}

pub type SharedRef = Arc<Mutex<Shared>>;

impl Shared {
    pub fn new(model_ready: bool) -> SharedRef {
        Arc::new(Mutex::new(Self {
            state: DevState::Booting,
            warmup_remaining_s: 0,
            measurement_id: None,
            samples_done: 0,
            samples_total: 0,
            sensors: SensorStatus::default(),
            live: None,
            last_error: None,
            last_event: None,
            ota_state: "IDLE".into(),
            ota_progress: 0.0,
            ota_message: None,
            sample_period_ms: crate::config::DEFAULT_PERIOD_MS,
            model_ready,
            pending_uploads: 0,
        }))
    }
}

/// Perintah dari backend Kelas C (lewat balasan heartbeat atau topik MQTT coffee/command/<ID>).
/// Field lain yang dikirim backend (device_id, status, created_at, …) diabaikan.
#[derive(Clone, Debug, Deserialize)]
pub struct ServerCommand {
    pub id: i64,
    /// `type` (endpoint /api/devices/:id/commands) atau `command` (endpoint lama /api/device/command).
    #[serde(rename = "type", alias = "command")]
    pub kind: String,
    pub duration_s: Option<u32>,
    pub sample_period_ms: Option<u32>,
    pub session_id: Option<String>,
}

/// Perintah untuk thread akuisisi.
pub enum AcqCommand {
    Start { session_id: String, duration_s: u32, period_ms: u32 },
    /// `cmd_id` = id perintah server (untuk ack berisi nilai baseline), None bila dari lokal.
    ZeroBaseline { cmd_id: Option<i64> },
    SetPeriod(u32),
}

/// Pesan dari thread akuisisi → thread jaringan.
pub enum Outgoing {
    /// Payload JSON hasil klasifikasi (format TelemetryPayload backend Kelas C).
    /// Dikirim berurutan, diulang sampai berhasil.
    Telemetry(String),
    /// Hasil zero baseline (tegangan rata-rata 10 s per kanal) → ack ke server.
    ZeroBaseline { cmd_id: Option<i64>, values: Vec<Option<f32>> },
}
