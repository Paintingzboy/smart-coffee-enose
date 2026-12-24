//! Appendix B offer/chunk transport mapped to ThingsBoard RPC.
use super::*;
use crate::mqtt::Mqtt;
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Offer {
    schema_version: String,
    campaign_id: String,
    device_id: String,
    ts: String,
    fw_version: String,
    fw_version_code: u64,
    fw_sha256: String,
    fw_size_byte: usize,
    chunk_size_byte: usize,
    chunk_count: usize,
    chunk_encoding: String,
    min_fw_version_code: u64,
    allow_downgrade: bool,
    timeout_unduh_s: u64,
    timeout_self_test_s: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Chunk {
    schema_version: String,
    campaign_id: String,
    device_id: String,
    seq: usize,
    total: usize,
    data: String,
    chunk_sha256: String,
}

struct Download {
    campaign: Campaign,
    slot: PassiveSlot,
    deadline: Instant,
    expected: [u8; 32],
}

#[derive(Default)]
pub struct RpcOta {
    download: Option<Download>,
}

impl RpcOta {
    pub fn active(&self) -> bool {
        self.download.is_some()
    }

    pub fn tick(&mut self, shared: &SharedRef, uptime: u64) {
        if self
            .download
            .as_ref()
            .is_some_and(|d| Instant::now() >= d.deadline)
        {
            self.fail(shared, "unduh_tidak_lengkap", uptime);
        }
    }

    pub fn receive(
        &mut self,
        offer: bool,
        value: Value,
        mqtt: &mut Mqtt,
        shared: &SharedRef,
        nvs: &EspDefaultNvsPartition,
        uptime: u64,
    ) -> Result<()> {
        if offer {
            let offer: Offer = serde_json::from_value(value)?;
            ensure!(
                offer.schema_version == "1.0" && offer.device_id == DEVICE_ID,
                "manifes_tidak_sah"
            );
            if let Some(download) = self.download.as_ref() {
                if download.campaign.id == offer.campaign_id {
                    report(
                        &mut Http::new(),
                        &download.campaign,
                        "DOWNLOADING",
                        "DOWNLOADING",
                        download.slot.received(),
                        None,
                        uptime,
                    );
                }
                return Ok(());
            }
            if shared.lock().unwrap().state != DevState::Idle {
                return Ok(());
            }
            return self.offer(offer, shared, uptime);
        }
        let chunk: Chunk = serde_json::from_value(value)?;
        let Some(download) = self.download.as_mut() else {
            return Ok(());
        };
        ensure!(
            chunk.campaign_id == download.campaign.id
                && chunk.device_id == DEVICE_ID
                && chunk.schema_version == "1.0",
            "manifes_tidak_sah"
        );
        let data = STANDARD.decode(&chunk.data).context("manifes_tidak_sah")?;
        let expected = decode_sha256(&chunk.chunk_sha256).context("manifes_tidak_sah")?;
        let hash_ok = digest(&data) == expected;
        let accepted = download.slot.put(chunk.seq, chunk.total, &data, expected);
        let ack = json!({"campaign_id":chunk.campaign_id, "seq":chunk.seq,
            "diterima":accepted.is_ok(), "chunk_hash_cocok":hash_ok});
        let delivery = mqtt.send("iot5_ota_ack", &ack.to_string(), true);
        if let Err(error) = accepted {
            self.fail(
                shared,
                if hash_ok {
                    "tulis_flash_gagal"
                } else {
                    "hash_tidak_cocok"
                },
                uptime,
            );
            return Err(error);
        }
        delivery?;
        let done = download.slot.received();
        let total = download.slot.total();
        progress(shared, "DOWNLOADING", done, total);
        if done == total {
            return self.finish(shared, nvs, uptime);
        }
        if done % 16 == 0 {
            report(
                &mut Http::new(),
                &download.campaign,
                "DOWNLOADING",
                "DOWNLOADING",
                done,
                None,
                uptime,
            );
        }
        Ok(())
    }

    fn offer(&mut self, offer: Offer, shared: &SharedRef, uptime: u64) -> Result<()> {
        ensure!(
            !offer.campaign_id.is_empty()
                && offer.campaign_id.len() <= 64
                && offer
                    .campaign_id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
                && offer.fw_version.len() <= 32
                && offer
                    .fw_version
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-')),
            "manifes_tidak_sah"
        );
        let c = Campaign {
            id: offer.campaign_id,
            target: offer.fw_version,
            total: offer.chunk_count,
            active_slot: slot_name(unsafe { sys::esp_ota_get_running_partition() }),
            target_slot: slot_name(unsafe {
                sys::esp_ota_get_next_update_partition(std::ptr::null())
            }),
            rollback: None,
        };
        let mut http = Http::new();
        report(&mut http, &c, "IDLE", "OFFERED", 0, None, uptime);
        let accepted = (|| -> Result<_> {
            ensure!(
                offer.ts.len() <= 48 && offer.ts.ends_with('Z'),
                "manifes_tidak_sah"
            );
            ensure!(
                offer.chunk_encoding == "base64"
                    && (256..=2048).contains(&offer.chunk_size_byte)
                    && offer.chunk_size_byte % 16 == 0
                    && (30..=900).contains(&offer.timeout_unduh_s)
                    && offer.timeout_self_test_s == SELF_TEST_LIMIT.as_secs(),
                "manifes_tidak_sah"
            );
            let current = monotonic_code(FW_VERSION).context("manifes_tidak_sah")?;
            let target = monotonic_code(&c.target).context("manifes_tidak_sah")?;
            ensure!(target == offer.fw_version_code, "manifes_tidak_sah");
            ensure!(
                !offer.allow_downgrade && target > current && current >= offer.min_fw_version_code,
                "versi_turun"
            );
            ensure!(
                offer.fw_size_byte.div_ceil(offer.chunk_size_byte) == offer.chunk_count,
                "manifes_tidak_sah"
            );
            let expected = decode_sha256(&offer.fw_sha256).context("manifes_tidak_sah")?;
            let slot = PassiveSlot::begin(offer.fw_size_byte, offer.chunk_size_byte)?;
            Ok((expected, slot))
        })();
        match accepted {
            Ok((expected, slot)) => {
                report(&mut http, &c, "OFFERED", "DOWNLOADING", 0, None, uptime);
                shared.lock().unwrap().state = DevState::Ota;
                progress(shared, "DOWNLOADING", 0, slot.total());
                self.download = Some(Download {
                    campaign: c,
                    slot,
                    expected,
                    deadline: Instant::now() + Duration::from_secs(offer.timeout_unduh_s),
                });
                Ok(())
            }
            Err(error) => {
                let text = error.to_string();
                let reason = match text.as_str() {
                    "versi_turun" | "ukuran_melebihi_slot" | "manifes_tidak_sah" => &text,
                    _ => "tulis_flash_gagal",
                };
                report(&mut http, &c, "OFFERED", "FAILED", 0, Some(reason), uptime);
                Err(error)
            }
        }
    }

    fn finish(
        &mut self,
        shared: &SharedRef,
        nvs: &EspDefaultNvsPartition,
        uptime: u64,
    ) -> Result<()> {
        let Some(download) = self.download.take() else {
            return Ok(());
        };
        let Download {
            campaign: c,
            slot,
            expected,
            ..
        } = download;
        let mut http = Http::new();
        report(
            &mut http,
            &c,
            "DOWNLOADING",
            "VERIFYING",
            c.total,
            None,
            uptime,
        );
        let result = (|| -> Result<()> {
            let store = EspNvs::<NvsDefault>::new(nvs.clone(), NVS_NS, true)?;
            store.set_str(KEY_PENDING, &serde_json::to_string(&c)?)?;
            if let Err(error) = slot.finish(expected) {
                let _ = store.remove(KEY_PENDING);
                return Err(error);
            }
            Ok(())
        })();
        if let Err(error) = result {
            let reason = if error.to_string() == "hash_tidak_cocok" {
                "hash_tidak_cocok"
            } else {
                "tulis_flash_gagal"
            };
            report(
                &mut http,
                &c,
                "VERIFYING",
                "FAILED",
                c.total,
                Some(reason),
                uptime,
            );
            shared.lock().unwrap().state = DevState::Idle;
            progress(shared, "FAILED", c.total, c.total);
            return Err(error);
        }
        report(
            &mut http,
            &c,
            "VERIFYING",
            "READY_TO_BOOT",
            c.total,
            None,
            uptime,
        );
        report(
            &mut http,
            &c,
            "READY_TO_BOOT",
            "REBOOTING",
            c.total,
            None,
            uptime,
        );
        esp_idf_svc::hal::reset::restart();
    }

    fn fail(&mut self, shared: &SharedRef, reason: &str, uptime: u64) {
        if let Some(download) = self.download.take() {
            let got = download.slot.received();
            let total = download.slot.total();
            report(
                &mut Http::new(),
                &download.campaign,
                "DOWNLOADING",
                "FAILED",
                got,
                Some(reason),
                uptime,
            );
            shared.lock().unwrap().state = DevState::Idle;
            progress(shared, "FAILED", got, total);
        }
    }
}

fn monotonic_code(version: &str) -> Option<u64> {
    let [major, minor, patch] = version_code(version)?;
    (minor < 1000 && patch < 1000)
        .then_some(u64::from(major) * 1_000_000 + u64::from(minor) * 1000 + u64::from(patch))
}
