//! Thread jaringan untuk backend Kelas C (CoffeeSense):
//!
//!   • Heartbeat  : POST /api/devices/<ID>/heartbeat tiap 5 s (status + 8 tegangan live);
//!                  balasannya bisa membawa perintah dashboard.
//!   • Perintah   : dari balasan heartbeat ATAU topik MQTT coffee/command/<ID> (duplikat dibuang),
//!                  dikonfirmasi lewat POST /api/devices/<ID>/ack.
//!   • Hasil sesi : HANYA MQTT coffee/telemetry (syarat dosen: tanpa HTTP). Selama backend belum
//!                  berlangganan MQTT (/api/status → mqtt.configured = false), hasil DITAHAN di
//!                  ESP32 dan dikirim begitu MQTT backend aktif — tidak hilang.
//!   • OTA        : ThingsBoard Cloud lewat MQTT (lihat tb.rs & ota.rs).

use crate::acquisition::new_session_id;
use crate::config::*;
use crate::mqtt::Mqtt;
use crate::ota;
use crate::shared::*;
use crate::tb::Tb;
use anyhow::{bail, Result};
use esp_idf_svc::{
    http::{
        client::{Configuration as HttpConfig, EspHttpConnection},
        Method,
    },
    nvs::EspDefaultNvsPartition,
    wifi::{BlockingWifi, EspWifi},
};
use log::*;
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Klien HTTP(S) sederhana dengan sertifikat CA bawaan ESP-IDF (crt bundle).
pub struct Http {
    conn: Option<EspHttpConnection>,
}

impl Http {
    pub fn new() -> Self {
        Self { conn: None }
    }

    fn connection(&mut self) -> Result<&mut EspHttpConnection> {
        if self.conn.is_none() {
            self.conn = Some(EspHttpConnection::new(&HttpConfig {
                timeout: Some(Duration::from_secs(20)),
                crt_bundle_attach: Some(esp_idf_svc::sys::esp_crt_bundle_attach),
                buffer_size: Some(4096),
                buffer_size_tx: Some(1024),
                keep_alive_enable: true,
                ..Default::default()
            })?);
        }
        Ok(self.conn.as_mut().unwrap())
    }

    /// Kirim request; mengembalikan (status, body). Koneksi dibuat ulang bila error.
    pub fn request(&mut self, method: Method, url: &str, body: Option<&[u8]>) -> Result<(u16, Vec<u8>)> {
        let r = self.request_inner(method, url, body);
        if r.is_err() {
            self.conn = None;
        }
        r
    }

    fn request_inner(&mut self, method: Method, url: &str, body: Option<&[u8]>) -> Result<(u16, Vec<u8>)> {
        let len = body.map(|b| b.len()).unwrap_or(0).to_string();
        let mut headers: Vec<(&str, &str)> = Vec::new();
        if body.is_some() {
            headers.push(("Content-Type", "application/json"));
            headers.push(("Content-Length", len.as_str()));
        }
        let conn = self.connection()?;
        conn.initiate_request(method, url, &headers)?;
        if let Some(b) = body {
            conn.write_all(b)?;
        }
        conn.initiate_response()?;
        let status = conn.status();
        let mut out = Vec::new();
        let mut buf = [0u8; 512];
        loop {
            let n = conn.read(&mut buf)?;
            if n == 0 {
                break;
            }
            if out.len() < 32 * 1024 {
                out.extend_from_slice(&buf[..n]);
            }
        }
        Ok((status, out))
    }

    /// GET/POST JSON ke backend; error bila status bukan 2xx.
    pub fn api(&mut self, method: Method, path: &str, body: Option<&str>) -> Result<Vec<u8>> {
        let (status, resp) = self.request(method, &api_url(path), body.map(str::as_bytes))?;
        if !(200..300).contains(&status) {
            bail!("{path} → HTTP {status}: {}", String::from_utf8_lossy(&resp[..resp.len().min(200)]));
        }
        Ok(resp)
    }
}

pub fn api_url(path: &str) -> String {
    format!("{}{}", SERVER_URL.trim_end_matches('/'), path)
}

pub struct NetCtx {
    pub wifi: BlockingWifi<EspWifi<'static>>,
    pub nvs: EspDefaultNvsPartition,
    pub shared: SharedRef,
    pub rx: Receiver<Outgoing>,
    pub acq_tx: Sender<AcqCommand>,
    pub abort: Arc<AtomicBool>,
}

struct Loop {
    http: Http,
    mqtt: Option<Mqtt>,
    tb: Option<Tb>,
    /// Telemetry versi firmware/hasil OTA, dikirim ke ThingsBoard begitu tersambung.
    fw_report: Option<Value>,
    /// Backend Kelas C sudah berlangganan MQTT? (None = belum diketahui)
    server_mqtt: Option<bool>,
    /// ID perintah yang sudah diproses (perintah bisa datang lewat heartbeat DAN MQTT).
    seen: VecDeque<i64>,
    last_ack: Option<i64>,
    ota_requested: bool,
    reboot_pending: bool,
}

pub fn run(mut ctx: NetCtx) {
    let boot = Instant::now();
    let mut lp = Loop { http: Http::new(), mqtt: None, tb: None, fw_report: None, server_mqtt: None, seen: VecDeque::new(), last_ack: None, ota_requested: false, reboot_pending: false };
    let mut telemetry: VecDeque<String> = VecDeque::new();
    let mut baselines: VecDeque<(Option<i64>, Vec<Option<f32>>)> = VecDeque::new();
    let mut last_hb = Instant::now() - Duration::from_secs(60);
    let mut last_status = Instant::now() - Duration::from_secs(3600);
    let mut last_ota = Instant::now();
    let mut last_wifi_try = Instant::now() - Duration::from_secs(60);
    let mut last_mqtt_try = Instant::now() - Duration::from_secs(60);
    // Jeda antar percobaan ulang kirim hasil / ack baseline — jangan membanjiri server saat gagal.
    let mut next_send = Instant::now();
    let mut first_ok = false;

    loop {
        // 1. Ambil semua pesan dari thread akuisisi
        while let Ok(msg) = ctx.rx.try_recv() {
            match msg {
                Outgoing::Telemetry(body) => telemetry.push_back(body),
                Outgoing::ZeroBaseline { cmd_id, values } => baselines.push_back((cmd_id, values)),
            }
        }
        ctx.shared.lock().unwrap().pending_uploads = telemetry.len() as u32;

        // 2. WiFi
        if !ctx.wifi.is_connected().unwrap_or(false) {
            if last_wifi_try.elapsed() > Duration::from_secs(10) {
                last_wifi_try = Instant::now();
                warn!("WiFi terputus — mencoba menyambung ulang");
                let _ = ctx.wifi.connect().and_then(|_| ctx.wifi.wait_netif_up());
            }
            std::thread::sleep(Duration::from_millis(300));
            continue;
        }

        // 3. MQTT — klien dibuat sekali, selanjutnya menyambung ulang sendiri
        if lp.mqtt.is_none() && last_mqtt_try.elapsed() > Duration::from_secs(10) {
            last_mqtt_try = Instant::now();
            match Mqtt::new() {
                Ok(m) => lp.mqtt = Some(m),
                Err(e) => error!("MQTT tidak bisa dibuat: {e:#}"),
            }
        }
        let mut mqtt_cmds = Vec::new();
        if let Some(m) = lp.mqtt.as_mut() {
            m.poll();
            while let Some(cmd) = m.take_command() {
                mqtt_cmds.push(cmd);
            }
        }
        for cmd in mqtt_cmds {
            handle_command(&mut lp, &ctx, cmd);
        }

        // 3b. ThingsBoard (OTA) — koneksi MQTT kedua
        if lp.tb.is_none() && !TB_TOKEN.is_empty() && lp.mqtt.is_some() && last_mqtt_try.elapsed() > Duration::from_secs(5) {
            match Tb::new() {
                Ok(t) => lp.tb = Some(t),
                Err(e) => {
                    error!("ThingsBoard MQTT tidak bisa dibuat: {e:#}");
                    last_mqtt_try = Instant::now();
                }
            }
        }
        if let Some(t) = lp.tb.as_mut() {
            t.poll();
            if t.is_connected() {
                if let Some(rep) = lp.fw_report.take() {
                    t.telemetry(rep);
                }
            }
            if t.take_fw_pushed() {
                lp.ota_requested = true;
            }
        }

        // 4. Apakah backend sudah berlangganan MQTT? (hasil sesi hanya dikirim bila ya)
        if last_status.elapsed() >= Duration::from_secs(SERVER_STATUS_S) {
            last_status = Instant::now();
            match lp.http.api(Method::Get, "/api/status", None).and_then(|b| Ok(serde_json::from_slice::<Value>(&b)?)) {
                Ok(v) => {
                    let on = v["mqtt"]["configured"].as_bool().unwrap_or(false);
                    if lp.server_mqtt != Some(on) {
                        if on {
                            info!("Backend Kelas C: MQTT aktif → hasil sesi dikirim lewat MQTT");
                        } else {
                            warn!("Backend Kelas C: MQTT BELUM aktif (MQTT_HOST kosong) → hasil sesi ditahan di ESP32 sampai aktif");
                        }
                    }
                    lp.server_mqtt = Some(on);
                }
                Err(e) => warn!("Cek /api/status gagal: {e:#}"),
            }
        }

        // 5. Hasil sesi — HANYA MQTT, berurutan, diulang tiap RETRY_S sampai PUBACK diterima
        while telemetry.len() > MAX_HELD {
            telemetry.pop_front();
            warn!("Antrean hasil penuh ({MAX_HELD}) — hasil tertua dibuang");
        }
        if lp.server_mqtt == Some(true) {
            while Instant::now() >= next_send {
                let Some(body) = telemetry.front() else { break };
                let r = match lp.mqtt.as_mut() {
                    Some(m) => m.publish_telemetry(body),
                    None => Err(anyhow::anyhow!("klien MQTT belum dibuat")),
                };
                match r {
                    Ok(()) => {
                        info!("Hasil sesi terkirim lewat MQTT ({MQTT_TOPIC})");
                        telemetry.pop_front();
                    }
                    Err(e) => {
                        warn!("Kirim hasil lewat MQTT gagal (diulang {RETRY_S} detik lagi): {e:#}");
                        next_send = Instant::now() + Duration::from_secs(RETRY_S);
                    }
                }
            }
        }

        // 6. Hasil zero baseline → ack berisi nilai baseline
        while Instant::now() >= next_send {
            let Some((cmd_id, values)) = baselines.front() else { break };
            let body = json!({ "command_id": cmd_id.unwrap_or(0), "status": "executed",
                               "message": "Zero baseline direkam (rata-rata 10 s)", "zero_baseline": values }).to_string();
            match lp.http.api(Method::Post, &format!("/api/devices/{DEVICE_ID}/ack"), Some(&body)) {
                Ok(_) => {
                    baselines.pop_front();
                }
                Err(e) => {
                    warn!("Kirim zero baseline gagal (diulang {RETRY_S} detik lagi): {e:#}");
                    next_send = Instant::now() + Duration::from_secs(RETRY_S);
                }
            }
        }

        // 7. Heartbeat (balasannya bisa membawa perintah)
        if last_hb.elapsed() >= Duration::from_millis(HEARTBEAT_MS) {
            last_hb = Instant::now();
            let body = heartbeat_body(&ctx, &lp, boot);
            let path = format!("/api/devices/{DEVICE_ID}/heartbeat");
            match lp.http.api(Method::Post, &path, Some(&body)).and_then(|b| Ok(serde_json::from_slice::<Value>(&b)?)) {
                Ok(v) => {
                    if !first_ok {
                        // Firmware baru berhasil bicara dengan server → tandai image OTA valid (cegah rollback)
                        first_ok = true;
                        info!("Terhubung ke backend Kelas C ({SERVER_URL})");
                        lp.fw_report = Some(ota::confirm_boot(&ctx.nvs, &ctx.shared));
                    }
                    match v.get("command") {
                        Some(c) if !c.is_null() => match serde_json::from_value::<ServerCommand>(c.clone()) {
                            Ok(cmd) => handle_command(&mut lp, &ctx, cmd),
                            Err(e) => warn!("Perintah tidak valid: {e}"),
                        },
                        _ => {}
                    }
                }
                Err(e) => warn!("Heartbeat gagal: {e:#}"),
            }
        }

        if lp.reboot_pending {
            warn!("Restart atas perintah dashboard");
            std::thread::sleep(Duration::from_millis(500));
            esp_idf_svc::hal::reset::restart();
        }

        // 8. OTA (hanya saat idle — tidak pernah memotong perekaman)
        let idle = ctx.shared.lock().unwrap().state == DevState::Idle;
        let tb_ready = lp.tb.as_ref().map(|t| t.is_connected()).unwrap_or(false);
        if idle && tb_ready && (lp.ota_requested || last_ota.elapsed() >= Duration::from_secs(OTA_POLL_S)) {
            lp.ota_requested = false;
            last_ota = Instant::now();
            if let Err(e) = ota::check_and_update(&ctx.shared, &ctx.nvs, lp.tb.as_mut().unwrap()) {
                warn!("OTA: {e:#}");
            }
        }

        std::thread::sleep(Duration::from_millis(200));
    }
}

const RETRY_S: u64 = 15;
/// Hasil sesi yang boleh ditahan di RAM selama MQTT backend belum aktif (1 hasil per ±9 menit).
const MAX_HELD: usize = 100;

fn ack(lp: &mut Loop, id: i64, status: &str, message: &str) {
    let body = json!({ "command_id": id, "status": status, "message": message }).to_string();
    if let Err(e) = lp.http.api(Method::Post, &format!("/api/devices/{DEVICE_ID}/ack"), Some(&body)) {
        warn!("Ack perintah {id} gagal: {e:#}");
    }
}

fn handle_command(lp: &mut Loop, ctx: &NetCtx, cmd: ServerCommand) {
    if lp.seen.contains(&cmd.id) {
        return; // sudah diterima lewat jalur lain
    }
    lp.seen.push_back(cmd.id);
    while lp.seen.len() > 32 {
        lp.seen.pop_front();
    }
    lp.last_ack = Some(cmd.id);
    info!("Perintah dari server: {} (id {})", cmd.kind, cmd.id);
    let state = ctx.shared.lock().unwrap().state;
    match cmd.kind.as_str() {
        "start" => {
            if state != DevState::Idle {
                ack(lp, cmd.id, "rejected", &format!("Perangkat sedang {}", state.as_str()));
                return;
            }
            let sid = cmd.session_id.clone().filter(|s| !s.trim().is_empty()).unwrap_or_else(new_session_id);
            let period = cmd.sample_period_ms.unwrap_or(ctx.shared.lock().unwrap().sample_period_ms);
            ctx.abort.store(false, Ordering::SeqCst);
            let _ = ctx.acq_tx.send(AcqCommand::Start { session_id: sid.clone(), duration_s: cmd.duration_s.unwrap_or(DEFAULT_DURATION_S), period_ms: period });
            ack(lp, cmd.id, "executed", &format!("Sesi {sid} dimulai"));
        }
        "stop" => {
            ctx.abort.store(true, Ordering::SeqCst);
            ack(lp, cmd.id, "executed", "Perekaman dihentikan");
        }
        "zero_baseline" => {
            if state != DevState::Idle {
                ack(lp, cmd.id, "rejected", &format!("Perangkat sedang {}", state.as_str()));
                return;
            }
            // Ack dikirim setelah 10 detik pengukuran, bersama nilai baseline.
            let _ = ctx.acq_tx.send(AcqCommand::ZeroBaseline { cmd_id: Some(cmd.id) });
        }
        "set_config" => match cmd.sample_period_ms {
            Some(p) => {
                let _ = ctx.acq_tx.send(AcqCommand::SetPeriod(p));
                ack(lp, cmd.id, "executed", &format!("Interval sampling {p} ms"));
            }
            None => ack(lp, cmd.id, "rejected", "sample_period_ms kosong"),
        },
        "check_ota" => {
            lp.ota_requested = true;
            let msg = if TB_TOKEN.is_empty() { "OTA nonaktif (TB_TOKEN kosong)" } else { "Memeriksa firmware baru di ThingsBoard" };
            ack(lp, cmd.id, "executed", msg);
        }
        "reboot" => {
            ack(lp, cmd.id, "executed", "Restart");
            lp.reboot_pending = true;
        }
        other => ack(lp, cmd.id, "rejected", &format!("Perintah '{other}' tidak dikenal")),
    }
}

fn heartbeat_body(ctx: &NetCtx, lp: &Loop, boot: Instant) -> String {
    let (ip, mac, rssi) = {
        let w = ctx.wifi.wifi();
        let ip = w.sta_netif().get_ip_info().map(|i| i.ip.to_string()).ok();
        let mac = w.sta_netif().get_mac().ok().map(|m| {
            m.iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(":")
        });
        (ip, mac, w.get_rssi().ok())
    };
    let mqtt_on = lp.mqtt.as_ref().map(|m| m.is_connected()).unwrap_or(false);
    let tb_on = lp.tb.as_ref().map(|t| t.is_connected()).unwrap_or(false);
    let s = ctx.shared.lock().unwrap();
    json!({
        "fw_title": FW_TITLE,
        "fw_version": FW_VERSION,
        "ip": ip, "mac": mac, "rssi": rssi,
        "uptime_s": boot.elapsed().as_secs(),
        "free_heap": unsafe { esp_idf_svc::sys::esp_get_free_heap_size() },
        "min_free_heap": unsafe { esp_idf_svc::sys::esp_get_minimum_free_heap_size() },
        "state": s.state.as_str(),
        "warmup_remaining_s": s.warmup_remaining_s,
        "measurement_id": s.measurement_id,
        "samples_done": s.samples_done,
        "samples_total": s.samples_total,
        "sensors": s.sensors,
        "live": s.live,
        "last_error": s.last_error,
        "last_event": s.last_event,
        "last_command_id": lp.last_ack,
        "ota": { "state": s.ota_state, "progress": s.ota_progress, "message": s.ota_message },
        "sample_period_ms": s.sample_period_ms,
        "model_ready": s.model_ready,
        "pending_uploads": s.pending_uploads,
        "mqtt_connected": mqtt_on,
        "thingsboard_connected": tb_on,
        "transport": if lp.server_mqtt == Some(true) && mqtt_on { "mqtt" } else { "mqtt (menunggu MQTT backend aktif)" },
    })
    .to_string()
}
