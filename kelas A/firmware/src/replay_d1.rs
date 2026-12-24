//! Serial protocol for pre-extracted D1 features. Shared with the host harness.
#[path = "inferensi.rs"]
pub(crate) mod inferensi;

use crate::model::{LABELS, MODEL_SHA256, N_CLASSES};
use inferensi::{classify, parse_features};
use std::fmt::Write;

pub struct ReplayResult<'a> {
    pub sample_id: &'a str,
    pub scores: [f32; N_CLASSES],
    pub label_idx: usize,
    pub elapsed_us: u64,
}

impl ReplayResult<'_> {
    pub fn label(&self) -> &'static str {
        LABELS[self.label_idx]
    }

    pub fn serial_line(&self) -> String {
        let mut line = format!(
            "D1_RESULT,{},{},{},{MODEL_SHA256}",
            self.sample_id, self.label(), self.elapsed_us,
        );
        for score in self.scores {
            write!(&mut line, ",{score:.9}").expect("String allocation");
        }
        line
    }
}

pub fn evaluate(command: &str) -> Result<ReplayResult<'_>, &'static str> {
    let (id, values) = command.split_once('|').ok_or("format harus D1|ID|FITUR")?;
    if id.is_empty()
        || id.len() > 64
        || !id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
    {
        return Err("ID replay tidak valid");
    }
    let (scores, label_idx, elapsed_us) = classify(&parse_features(values)?)?;
    Ok(ReplayResult { sample_id: id, scores, label_idx, elapsed_us })
}

pub fn serial_result(command: &str) -> Result<String, &'static str> {
    evaluate(command).map(|result| result.serial_line())
}
