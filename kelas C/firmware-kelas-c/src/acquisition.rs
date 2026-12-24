//! Thread akuisisi (prioritas utama): warm-up → idle (preview live) → rekam sesi 500 s.
//! Tidak pernah memanggil jaringan; hasil dikirim lewat channel ke thread jaringan,
//! sehingga gangguan WiFi tidak menimbulkan missing sample/jitter (handbook 10.5).

use crate::ads1115;
use crate::config::*;
use crate::dht22::Dht22;
use crate::ei_model::EiModel;
use crate::features::FeatureAccumulator;
use crate::shared::*;
use esp_idf_hal::i2c::I2cDriver;
use log::*;
use serde::Serialize;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const DHT_PERIOD: Duration = Duration::from_secs(2);

pub struct AcqCtx {
    pub i2c: I2cDriver<'static>,
    pub dht: Option<Dht22<'static>>,
    pub model: EiModel,
    pub shared: SharedRef,
    pub rx: Receiver<AcqCommand>,
    pub tx: SyncSender<Outgoing>,
    pub abort: Arc<AtomicBool>,
}

/// Payload hasil — field wajib mengikuti `TelemetryPayload` backend Kelas C
/// (device_id, predicted_class, confidence, session_id, temperature, humidity, co2, voc,
/// nh3, c6h6, validation_status, ground_truth). Field tambahan diabaikan backend
/// tetapi ikut tersimpan di log broker untuk penelusuran.
#[derive(Serialize)]
struct TelemetryPayload<'a> {
    device_id: String,
    predicted_class: String,
    confidence: f32,
    session_id: String,
    temperature: Option<f32>,
    humidity: Option<f32>,
    /// Tegangan (V), bukan ppm — lihat pemetaan CH_* di config.rs.
    co2: Option<f32>,
    voc: Option<f32>,
    nh3: Option<f32>,
    c6h6: Option<f32>,
    validation_status: Option<&'a str>,
    ground_truth: Option<String>,
    // ── tambahan (diabaikan backend Kelas C) ──
    fw_version: &'a str,
    model_version: String,
    inference_time_ms: f32,
    sample_count: usize,
    sample_duration_s: f32,
    sensor_late_mean: [f32; 8],
    sensor_peak_abs: [f32; 8],
    timestamp: String,
}

/// Batas panjang kolom NVARCHAR di dbo.coffee_predictions backend Kelas C.
/// Teks yang lebih panjang ditolak database (HTTP 500 "would be truncated").
const MAX_DEVICE_ID: usize = 64;
const MAX_SESSION_ID: usize = 64;
const MAX_CLASS: usize = 32;
const MAX_GROUND_TRUTH: usize = 32;

fn clip(s: &str, max: usize) -> String {
    s.chars().take(max).collect()
}

struct Env {
    last: Option<(f32, f32)>,
    last_ok: Option<Instant>,
    last_try: Instant,
}

impl AcqCtx {
    fn event(&self, session_id: Option<&str>, event: &str, message: Option<&str>) {
        let text = match (session_id, message) {
            (Some(s), Some(m)) => format!("{event} {s}: {m}"),
            (Some(s), None) => format!("{event} {s}"),
            (None, Some(m)) => format!("{event}: {m}"),
            (None, None) => event.to_string(),
        };
        info!("EVENT,{text}");
        let mut s = self.shared.lock().unwrap();
        if event == "failed" {
            s.last_error = message.map(str::to_string);
        }
        s.last_event = Some(text);
    }

    /// Baca DHT22 bila sudah ≥2 s sejak percobaan terakhir; nilai lama di-hold (zero-order hold).
    fn read_env(&mut self, env: &mut Env) {
        if env.last_try.elapsed() < DHT_PERIOD {
            return;
        }
        env.last_try = Instant::now();
        if let Some(d) = self.dht.as_mut() {
            match d.read() {
                Ok(v) => {
                    env.last = Some(v);
                    env.last_ok = Some(Instant::now());
                }
                Err(e) => debug!("DHT22: {e:#}"),
            }
        }
    }

    fn update_live(&mut self, r: &ads1115::Reading, env: &Env) {
        let mut s = self.shared.lock().unwrap();
        s.sensors.ads_a = r.chip_a_ok;
        s.sensors.ads_b = r.chip_b_ok;
        s.sensors.dht = env.last_ok.map(|t| t.elapsed() < Duration::from_secs(10)).unwrap_or(false);
        s.live = Some(LiveReading {
            v: r.raw.map(|x| x.map(ads1115::to_voltage)),
            temp_c: env.last.map(|e| e.0),
            rh_pct: env.last.map(|e| e.1),
        });
    }
}

pub fn run(mut ctx: AcqCtx) {
    let boot = Instant::now();
    let mut env = Env { last: None, last_ok: None, last_try: Instant::now() - DHT_PERIOD };
    let mut idle_since = Instant::now();
    loop {
        let left = WARMUP_SECONDS.saturating_sub(boot.elapsed().as_secs());
        {
            let mut s = ctx.shared.lock().unwrap();
            if s.state != DevState::Ota {
                s.state = if left > 0 { DevState::WarmingUp } else { DevState::Idle };
            }
            s.warmup_remaining_s = left as u32;
        }

        // Preview live setiap ±2 detik (untuk kartu sensor di dashboard)
        let r = ads1115::read_all(&mut ctx.i2c);
        ctx.read_env(&mut env);
        ctx.update_live(&r, &env);

        // Mode otomatis: mulai sesi baru setiap AUTO_START_MIN menit saat idle
        let mut cmd = ctx.rx.recv_timeout(Duration::from_secs(2));
        if cmd.is_err() && AUTO_START_MIN > 0 && left == 0 && idle_since.elapsed() >= Duration::from_secs(AUTO_START_MIN * 60) {
            info!("Mulai sesi otomatis (AUTO_START_MIN={AUTO_START_MIN})");
            cmd = Ok(AcqCommand::Start { session_id: new_session_id(), duration_s: DEFAULT_DURATION_S, period_ms: DEFAULT_PERIOD_MS });
        }

        match cmd {
            Ok(AcqCommand::Start { session_id, duration_s, period_ms }) => {
                if ctx.shared.lock().unwrap().state == DevState::Ota {
                    ctx.event(Some(&session_id), "failed", Some("Perangkat sedang update firmware"));
                } else if left > 0 {
                    ctx.event(Some(&session_id), "failed", Some(&format!("Sensor masih warm-up ({left} detik lagi)")));
                } else {
                    record(&mut ctx, &mut env, &session_id, duration_s, period_ms.clamp(500, 5000));
                }
                idle_since = Instant::now();
            }
            Ok(AcqCommand::ZeroBaseline { cmd_id }) => zero_baseline(&mut ctx, &mut env, cmd_id),
            Ok(AcqCommand::SetPeriod(p)) => {
                ctx.shared.lock().unwrap().sample_period_ms = p.clamp(500, 5000);
                info!("Interval sampling default = {p} ms");
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                error!("Channel perintah terputus");
                std::thread::sleep(Duration::from_secs(5));
            }
        }
    }
}

fn zero_baseline(ctx: &mut AcqCtx, env: &mut Env, cmd_id: Option<i64>) {
    info!("Merekam zero baseline 10 detik…");
    let mut sum = [0f64; 8];
    let mut n = [0u32; 8];
    for _ in 0..10 {
        let r = ads1115::read_all(&mut ctx.i2c);
        for k in 0..8 {
            if let Some(x) = r.raw[k] {
                sum[k] += ads1115::to_voltage(x) as f64;
                n[k] += 1;
            }
        }
        ctx.read_env(env);
        ctx.update_live(&r, env);
        std::thread::sleep(Duration::from_secs(1));
    }
    let values: Vec<Option<f32>> = (0..8).map(|k| (n[k] > 0).then(|| (sum[k] / n[k] as f64) as f32)).collect();
    info!("ZERO_BASELINE,{values:?}");
    ctx.event(None, "zero_baseline", Some("Baseline udara bersih direkam (rata-rata 10 s)"));
    let _ = ctx.tx.send(Outgoing::ZeroBaseline { cmd_id, values });
}

fn record(ctx: &mut AcqCtx, env: &mut Env, sid: &str, duration_s: u32, period_ms: u32) {
    let total = (duration_s as u64 * 1000 / period_ms as u64) as usize;
    let period = Duration::from_millis(period_ms as u64);

    // Cek sensor sebelum mulai
    let probe_a = ads1115::probe(&mut ctx.i2c, ads1115::ADDR_A);
    let probe_b = ads1115::probe(&mut ctx.i2c, ads1115::ADDR_B);
    let sensors_ok = probe_a && probe_b;
    if !sensors_ok && !ALLOW_MISSING_SENSORS {
        let msg = format!(
            "ADS1115 tidak terdeteksi:{}{}",
            if probe_a { "" } else { " 0x48" },
            if probe_b { "" } else { " 0x49" }
        );
        ctx.event(Some(sid), "failed", Some(&msg));
        return;
    }

    info!("MEASUREMENT_START,{sid},{total} sampel @ {period_ms} ms");
    {
        let mut s = ctx.shared.lock().unwrap();
        s.state = DevState::Recording;
        s.measurement_id = Some(sid.to_string());
        s.samples_done = 0;
        s.samples_total = total as u32;
        s.last_error = None;
    }
    ctx.event(Some(sid), "started", None);
    info!("RAW_CSV_HEADER,t_s,timestamp,mq3_raw,mq6_raw,mq7_raw,mq135_raw,tgs2600_raw,tgs2602_raw,tgs2611_raw,tgs2620_raw,mq3_v,mq6_v,mq7_v,mq135_v,tgs2600_v,tgs2602_v,tgs2611_v,tgs2620_v,temp_c,rh_pct,dht_age_s");

    let started = Instant::now();
    let first_ts = utc_now();
    let mut acc = FeatureAccumulator::new();
    let mut volts: Vec<[f32; 8]> = Vec::with_capacity(total);
    let (mut t_sum, mut h_sum, mut env_n) = (0f64, 0f64, 0u32);
    let mut jitter_bad = 0u32;
    let mut prev_t = 0f32;
    let mut done = 0usize;

    for idx in 0..total {
        // Timer monotonik (bukan delay berantai) → jitter tidak menumpuk
        let deadline = started + period * idx as u32;
        if let Some(w) = deadline.checked_duration_since(Instant::now()) {
            std::thread::sleep(w);
        }
        if ctx.abort.swap(false, Ordering::SeqCst) {
            info!("MEASUREMENT_CANCELLED,{sid},{idx}");
            reset_state(ctx);
            ctx.event(Some(sid), "cancelled", Some(&format!("Dihentikan pada sampel {idx}")));
            return;
        }
        let t_s = started.elapsed().as_secs_f32();
        if idx > 0 && ((t_s - prev_t) * 1000.0 - period_ms as f32).abs() > 50.0 {
            jitter_bad += 1;
        }
        prev_t = t_s;

        let r = ads1115::read_all(&mut ctx.i2c);
        ctx.read_env(env);
        let raw_u16: [u16; 8] = r.raw.map(|x| x.unwrap_or(0));
        let _ = acc.push(raw_u16, t_s);
        let v: [Option<f32>; 8] = r.raw.map(|x| x.map(ads1115::to_voltage));
        volts.push(v.map(|x| x.unwrap_or(0.0)));
        if let Some((t, h)) = env.last {
            t_sum += t as f64;
            h_sum += h as f64;
            env_n += 1;
        }
        log_csv(t_s, &r.raw, &v, env);
        ctx.update_live(&r, env);
        done = idx + 1;
        ctx.shared.lock().unwrap().samples_done = done as u32;
        if idx % 50 == 0 {
            info!("ACQUISITION,{}/{total}", idx + 1);
        }
    }

    // Fitur + inferensi TinyML
    ctx.shared.lock().unwrap().state = DevState::Uploading;
    let (predicted_class, confidence, inference_time_ms, model_version) = match ctx.model.predict(&volts) {
        Some(p) => {
            info!("PREDICTION,{},{:.3}", p.label, p.confidence);
            (p.label, p.confidence, p.inference_time_ms, p.model_version)
        }
        None => ("CAPTURE_ONLY".to_string(), 0.0, 0.0, "none".to_string()),
    };
    let late = acc.late_mean();
    // Kanal dari chip yang tidak terbaca → null, bukan 0 V palsu
    let ch = |k: usize| {
        let chip_ok = if k < 4 { probe_a } else { probe_b };
        (chip_ok && late[k].is_finite()).then_some(late[k])
    };
    let payload = TelemetryPayload {
        device_id: clip(DEVICE_ID, MAX_DEVICE_ID),
        predicted_class: clip(&predicted_class, MAX_CLASS),
        confidence,
        session_id: clip(sid, MAX_SESSION_ID),
        temperature: (env_n > 0).then(|| (t_sum / env_n as f64) as f32),
        humidity: (env_n > 0).then(|| (h_sum / env_n as f64) as f32),
        co2: ch(CH_CO2),
        voc: ch(CH_VOC),
        nh3: ch(CH_NH3),
        c6h6: ch(CH_C6H6),
        validation_status: (!sensors_ok).then_some("REJECT"),
        ground_truth: (!sensors_ok).then(|| clip("Uji tanpa sensor", MAX_GROUND_TRUTH)),
        fw_version: FW_VERSION,
        model_version,
        inference_time_ms,
        sample_count: done,
        sample_duration_s: started.elapsed().as_secs_f32(),
        sensor_late_mean: late,
        sensor_peak_abs: acc.peak_abs(),
        timestamp: first_ts,
    };
    let body = serde_json::to_string(&payload).unwrap_or_default();
    info!("TELEMETRY_PAYLOAD,{body}");
    let _ = ctx.tx.send(Outgoing::Telemetry(body));
    let note = (jitter_bad > 0).then(|| format!("{jitter_bad} sampel di luar toleransi jitter ±50 ms"));
    ctx.event(Some(sid), "completed", note.as_deref());
    info!("MEASUREMENT_COMPLETE,{sid},{done} rows");
    reset_state(ctx);
}

fn reset_state(ctx: &AcqCtx) {
    let mut s = ctx.shared.lock().unwrap();
    s.state = DevState::Idle;
    s.measurement_id = None;
    s.samples_done = 0;
    s.samples_total = 0;
}

/// Data mentah tetap dicetak sebagai CSV ke serial (backend Kelas C tidak menyimpan data mentah).
fn log_csv(t_s: f32, raw: &[Option<u16>; 8], v: &[Option<f32>; 8], env: &Env) {
    let o = |x: Option<f32>, d: usize| x.map(|v| format!("{v:.d$}")).unwrap_or_default();
    let raw: Vec<String> = raw.iter().map(|x| x.map(|v| v.to_string()).unwrap_or_default()).collect();
    let v: Vec<String> = v.iter().map(|x| o(*x, 6)).collect();
    info!(
        "RAW_CSV,{t_s:.3},{},{},{},{},{},{}",
        utc_now(),
        raw.join(","),
        v.join(","),
        o(env.last.map(|e| e.0), 1),
        o(env.last.map(|e| e.1), 1),
        env.last_ok.map(|t| t.elapsed().as_secs().to_string()).unwrap_or_default()
    );
}

/// ID sesi baru dari waktu UTC, mis. "MS-20261019-133015" (atau berbasis uptime bila NTP belum sinkron).
pub fn new_session_id() -> String {
    let ts = utc_now();
    if ts.starts_with("1970") {
        format!("MS-BOOT-{}", unsafe { esp_idf_svc::sys::esp_timer_get_time() } / 1_000_000)
    } else {
        // "2026-10-19T13:30:15Z" → "MS-20261019-133015"
        let d: String = ts.chars().filter(|c| c.is_ascii_digit()).collect();
        format!("MS-{}-{}", &d[..8], &d[8..14])
    }
}

pub fn utc_now() -> String {
    let epoch = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    let days = epoch.div_euclid(86_400);
    let secs = epoch.rem_euclid(86_400);
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let mut year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = mp + if mp < 10 { 3 } else { -9 };
    year += i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z", secs / 3600, secs % 3600 / 60, secs % 60)
}
