//! Bounded BLE request assembly, independent of the GATT adapter.
use crate::model::{LABELS, MODEL_SHA256, N_FEATURES};
use crate::replay_d1::inferensi::{classify, parse_features};
use serde::Deserialize;
use serde_json::{json, Value};
use std::time::{Duration, Instant};

pub const DEVICE: &str = match option_env!("IOT5_DEVICE_ID") {
    Some(id) => id,
    None => "g01-b01",
};
pub const MODEL_ID: &str = "uci-d1-logreg-int8";
pub const SAMPLES: &str = include_str!("d1_ap_demo_samples.txt");
const MAX_REQUEST: usize = 16_384;
const FRAME_TIMEOUT: Duration = Duration::from_secs(15);

#[derive(Default)]
pub struct Receiver {
    pending: Option<(Instant, Vec<u8>)>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    id: String,
    mode: String,
    synthetic: bool,
    sample: Option<String>,
    values: Option<Vec<String>>,
}

impl Receiver {
    pub fn reset(&mut self) {
        self.pending = None;
    }

    pub fn frame(&mut self, frame: &[u8], uptime_ms: u64) -> Result<Option<Value>, &'static str> {
        let (&tag, bytes) = frame.split_first().ok_or("frame kosong")?;
        if tag == 0 {
            self.pending = Some((Instant::now(), Vec::new()));
        }
        if !matches!(tag, 0..=2) {
            self.reset();
            return Err("frame tidak dikenal");
        }
        let (started, buffer) = self
            .pending
            .as_mut()
            .ok_or("mulai unggahan terlebih dahulu")?;
        if started.elapsed() > FRAME_TIMEOUT || bytes.len() > MAX_REQUEST - buffer.len() {
            self.reset();
            return Err("unggahan kedaluwarsa atau melebihi batas");
        }
        *started = Instant::now();
        buffer.extend_from_slice(bytes);
        if tag != 2 {
            return Ok(None);
        }
        let (_, data) = self.pending.take().ok_or("unggahan tidak aktif")?;
        let request = serde_json::from_slice(&data).map_err(|_| "format input tidak sah")?;
        infer_request(request, uptime_ms).map(Some)
    }
}

fn infer_request(request: Request, uptime_ms: u64) -> Result<Value, &'static str> {
    if request.id.is_empty()
        || request.id.len() > 36
        || !request.id.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return Err("ID permintaan tidak sah");
    }
    let sample = match (
        request.mode.as_str(),
        request.synthetic,
        request.sample.as_deref(),
        request.values,
    ) {
        ("replay", _, Some(id), None) => {
            let line = SAMPLES
                .lines()
                .filter_map(|line| line.split_once('|'))
                .find(|(sample, _)| *sample == id)
                .ok_or("cuplikan UCI tidak ditemukan")?;
            parse_features(line.1)?
        }
        ("replay", true, _, Some(values)) | ("live", _, None, Some(values)) => {
            if values.len() != N_FEATURES {
                return Err("D1 memerlukan 416 fitur");
            }
            let mut sample = [0.0_f32; N_FEATURES];
            for (output, input) in sample.iter_mut().zip(values) {
                *output = input.parse().map_err(|_| "fitur D1 tidak numerik")?;
                if !output.is_finite() {
                    return Err("fitur harus hingga");
                }
            }
            sample
        }
        _ => return Err("fitur suntingan harus sintetis; live perlu vektor D1 lengkap"),
    };
    let (scores, index, micros) = classify(&sample)?;
    let scores = scores.map(|score| (score * 1_000_000.0).round() as u32);
    Ok(json!({
        "id": request.id, "device": DEVICE, "fw": env!("CARGO_PKG_VERSION"),
        "model": MODEL_ID, "sha": MODEL_SHA256, "label": LABELS[index], "ix": index,
        "scores": scores, "us": micros, "up": uptime_ms,
        "mode": request.mode, "synthetic": request.synthetic,
        "sample": request.sample
    }))
}
