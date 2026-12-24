//! Inference shared by the serial harness, the BLE gateway and OTA self-test.
use crate::model::{BIAS, INVERSE_SCALE, MEAN, N_CLASSES, N_FEATURES, WEIGHTS, WEIGHT_SCALE};
use std::time::Instant;

pub fn infer(sample: &[f32; N_FEATURES]) -> Option<([f32; N_CLASSES], usize)> {
    let mut accum = [0.0_f32; N_CLASSES];
    for (feature, value) in sample.iter().enumerate() {
        let normalized = (*value - MEAN[feature]) * INVERSE_SCALE[feature];
        for class in 0..N_CLASSES {
            accum[class] += normalized * f32::from(WEIGHTS[class][feature]);
        }
    }
    let mut best = 0;
    for class in 0..N_CLASSES {
        accum[class] = BIAS[class] + accum[class] * WEIGHT_SCALE[class];
        if !accum[class].is_finite() {
            return None;
        }
        if accum[class] > accum[best] {
            best = class;
        }
    }
    let max = accum[best];
    let mut total = 0.0;
    for value in &mut accum {
        *value = (*value - max).exp();
        total += *value;
    }
    for value in &mut accum {
        *value /= total;
    }
    Some((accum, best))
}

pub fn classify(
    sample: &[f32; N_FEATURES],
) -> Result<([f32; N_CLASSES], usize, u64), &'static str> {
    let start = Instant::now();
    let (scores, best) = infer(sample).ok_or("hasil inferensi di luar rentang")?;
    Ok((scores, best, start.elapsed().as_micros() as u64))
}

pub fn parse_features(values: &str) -> Result<[f32; N_FEATURES], &'static str> {
    let mut sample = [0.0_f32; N_FEATURES];
    let mut values = values.split(',');
    for target in &mut sample {
        let part = values.next().ok_or("jumlah fitur kurang")?;
        *target = part.parse().map_err(|_| "fitur bukan bilangan f32")?;
        if !target.is_finite() {
            return Err("fitur harus bernilai hingga");
        }
    }
    if values.next().is_some() {
        return Err("jumlah fitur berlebih");
    }
    Ok(sample)
}
