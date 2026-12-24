//! ThingsBoard OTA transport and the ESP32 slot lifecycle.
use crate::config::*;
use crate::mqtt::{nonce, utc_stamp};
use crate::net::Http;
use crate::ota_slot::{decode_sha256, digest, PassiveSlot};
use crate::shared::{DevState, SharedRef};
use anyhow::{bail, ensure, Context, Result};
use esp_idf_svc::{
    http::{
        client::{Configuration, EspHttpConnection},
        Method,
    },
    nvs::{EspDefaultNvsPartition, EspNvs, NvsDefault},
    ota::{EspOta, SlotState},
    sys,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::time::{Duration, Instant};

#[path = "ota_contract.rs"]
mod contract;
pub use contract::RpcOta;

const NVS_NS: &str = "gasota";
const KEY_PENDING: &str = "pending";
const CHUNK_SIZE: usize = 4096;
const DOWNLOAD_LIMIT: Duration = Duration::from_secs(180);
pub const SELF_TEST_LIMIT: Duration = Duration::from_secs(75);

#[derive(Deserialize, Serialize)]
struct Campaign {
    id: String,
    target: String,
    total: usize,
    active_slot: String,
    target_slot: String,
    rollback: Option<String>,
}

fn url(path: &str) -> String {
    format!("{}/api/v1/{TB_TOKEN}{path}", TB_URL.trim_end_matches('/'))
}

fn telemetry(http: &mut Http, body: Value) -> Result<()> {
    let (status, _) = http.post_json(&url("/telemetry"), &body.to_string(), &[])?;
    ensure!(
        (200..300).contains(&status),
        "telemetri OTA ditolak HTTP {status}"
    );
    Ok(())
}

fn report(
    http: &mut Http,
    c: &Campaign,
    previous: &str,
    state: &str,
    chunks: usize,
    reason: Option<&str>,
    uptime_ms: u64,
) {
    let (ts, sync) = utc_stamp();
    let active = slot_name(unsafe { sys::esp_ota_get_running_partition() });
    let value = json!({
        "schema_version": "1.0", "device_id": DEVICE_ID, "msg_id": format!("ota-{}", nonce()),
        "ts": ts, "ts_sync": sync, "uptime_ms": uptime_ms, "campaign_id": c.id,
        "state": state, "state_sebelumnya": previous, "alasan": reason,
        "chunk_diterima": chunks, "chunk_total": c.total,
        "fw_version_berjalan": FW_VERSION, "fw_version_sasaran": c.target,
        "slot_aktif": active, "slot_sasaran": c.target_slot, "synthetic": false
    });
    let legacy = match state {
        "CONFIRMED" => "UPDATED",
        "READY_TO_BOOT" | "REBOOTING" => "UPDATING",
        other => other,
    };
    if let Err(error) = telemetry(
        http,
        json!({
            "iot5_ota_status": value.to_string(), "current_fw_title": FW_TITLE,
            "current_fw_version": FW_VERSION, "target_fw_version": c.target, "fw_state": legacy, "fw_error": reason
        }),
    ) {
        log::warn!("Status OTA {state} tidak terkonfirmasi: {error}");
    }
}

fn progress(shared: &SharedRef, state: &str, done: usize, total: usize) {
    let mut s = shared.lock().unwrap();
    s.ota_state = state.into();
    s.ota_progress = if total > 0 {
        done as f32 / total as f32
    } else {
        0.0
    };
}

pub fn boot_pending() -> bool {
    EspOta::new()
        .and_then(|o| o.get_running_slot())
        .is_ok_and(|slot| slot.state == SlotState::Unverified)
}

pub fn rollback(nvs: &EspDefaultNvsPartition, reason: &str) -> Result<()> {
    let store = EspNvs::<NvsDefault>::new(nvs.clone(), NVS_NS, true)?;
    if let Some(mut c) = pending(&store) {
        c.rollback = Some(reason.into());
        store.set_str(KEY_PENDING, &serde_json::to_string(&c)?)?;
    }
    Err(EspOta::new()?.mark_running_slot_invalid_and_reboot().into())
}

fn pending(nvs: &EspNvs<NvsDefault>) -> Option<Campaign> {
    let mut buffer = [0u8; 384];
    let value = nvs.get_str(KEY_PENDING, &mut buffer).ok().flatten()?;
    serde_json::from_str(value).ok()
}

/// Called after a Wi-Fi session and an acknowledged MQTT heartbeat.
pub fn confirm_boot(nvs: &EspDefaultNvsPartition, shared: &SharedRef, uptime: u64) -> Result<bool> {
    let mut ota = EspOta::new()?;
    let store = EspNvs::<NvsDefault>::new(nvs.clone(), NVS_NS, true)?;
    let mut http = Http::new();
    let c = pending(&store);
    let slot = ota.get_running_slot()?;
    if slot.state == SlotState::Unverified {
        let Some(c) = c.as_ref().filter(|c| c.target == FW_VERSION) else {
            drop(ota);
            rollback(nvs, "self_test_gagal")?;
            return Ok(false);
        };
        if !cfg!(feature = "d1_replay_demo") {
            let adc = shared.lock().unwrap().live.as_ref().is_some_and(|live| {
                live.v
                    .iter()
                    .flatten()
                    .any(|v| v.is_finite() && (0.0..=4.096).contains(v))
            });
            if !adc {
                return Ok(false);
            }
        }
        report(
            &mut http,
            c,
            "REBOOTING",
            "SELF_TEST",
            c.total,
            None,
            uptime,
        );
        let replay_ok = include_str!("d1_ap_demo_samples.txt")
            .lines()
            .next()
            .and_then(|line| crate::replay_d1::serial_result(line).ok())
            .is_some_and(|result| result.split(',').nth(2) == Some("air"));
        if !replay_ok || FW_VERSION.ends_with("-failtest") {
            report(
                &mut http,
                c,
                "SELF_TEST",
                "ROLLED_BACK",
                c.total,
                Some("self_test_gagal"),
                uptime,
            );
            drop(ota);
            rollback(nvs, "self_test_gagal")?;
            return Ok(false);
        }
        ota.mark_running_slot_valid()?;
        if cfg!(feature = "d1_replay_demo") {
            log::info!("OTA CONFIRMED: demo replay D1 via USB, inferensi acuan dan MQTT lulus");
        }
        report(
            &mut http,
            c,
            "SELF_TEST",
            "CONFIRMED",
            c.total,
            None,
            uptime,
        );
    } else if let Some(c) = c.as_ref() {
        if c.target != FW_VERSION {
            report(
                &mut http,
                c,
                "REBOOTING",
                "ROLLED_BACK",
                c.total,
                Some(c.rollback.as_deref().unwrap_or("boot_gagal_watchdog")),
                uptime,
            );
        }
    } else {
        telemetry(
            &mut http,
            json!({ "current_fw_title": FW_TITLE, "current_fw_version": FW_VERSION }),
        )?;
    }
    if let Some(c) = c.as_ref() {
        report(
            &mut http,
            c,
            if c.target == FW_VERSION {
                "CONFIRMED"
            } else {
                "ROLLED_BACK"
            },
            "IDLE",
            c.total,
            Some("kampanye_selesai"),
            uptime,
        );
        store.remove(KEY_PENDING)?;
    }
    Ok(true)
}

pub fn check_and_update(
    shared: &SharedRef,
    nvs: &EspDefaultNvsPartition,
    boot: Instant,
) -> Result<()> {
    let mut http = Http::new();
    let (status, body) = http.request(
        Method::Get,
        &url(
            "/attributes?sharedKeys=fw_title,fw_version,fw_size,fw_checksum,fw_checksum_algorithm",
        ),
        None,
        &[],
    )?;
    ensure!(status == 200, "atribut OTA ditolak HTTP {status}");
    let value: Value = serde_json::from_slice(&body)?;
    let attrs = &value["shared"];
    let (Some(title), Some(version)) = (attrs["fw_title"].as_str(), attrs["fw_version"].as_str())
    else {
        return Ok(());
    };
    if title != FW_TITLE || version == FW_VERSION {
        return Ok(());
    }
    let size = attrs["fw_size"]
        .as_u64()
        .and_then(|s| usize::try_from(s).ok())
        .unwrap_or(0);
    if version.len() > 32
        || !version
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.'))
    {
        bail!("manifes_tidak_sah");
    }
    let campaign = Campaign {
        id: format!("ota-{}", nonce()),
        target: version.into(),
        total: size.div_ceil(CHUNK_SIZE),
        active_slot: slot_name(unsafe { sys::esp_ota_get_running_partition() }),
        target_slot: slot_name(unsafe { sys::esp_ota_get_next_update_partition(std::ptr::null()) }),
        rollback: None,
    };
    let uptime = || boot.elapsed().as_millis() as u64;
    report(&mut http, &campaign, "IDLE", "OFFERED", 0, None, uptime());
    shared.lock().unwrap().state = DevState::Ota;
    let mut received = 0;
    let mut state = "OFFERED";
    let outcome = (|| -> Result<()> {
        let running = version_code(FW_VERSION).context("manifes_tidak_sah")?;
        let next = version_code(version).context("manifes_tidak_sah")?;
        ensure!(next > running, "versi_turun");
        ensure!(
            attrs["fw_checksum_algorithm"]
                .as_str()
                .is_some_and(|a| a.eq_ignore_ascii_case("SHA256"))
                && size > 0,
            "manifes_tidak_sah"
        );
        let expected = attrs["fw_checksum"]
            .as_str()
            .and_then(decode_sha256)
            .context("manifes_tidak_sah")?;
        let mut slot = PassiveSlot::begin(size, CHUNK_SIZE)?;
        state = "DOWNLOADING";
        report(&mut http, &campaign, "OFFERED", state, 0, None, uptime());
        let mut conn = EspHttpConnection::new(&Configuration {
            timeout: Some(Duration::from_secs(10)),
            buffer_size: Some(CHUNK_SIZE),
            crt_bundle_attach: Some(sys::esp_crt_bundle_attach),
            ..Default::default()
        })?;
        let path = format!(
            "/firmware?title={}&version={}",
            encode(title),
            encode(version)
        );
        conn.initiate_request(Method::Get, &url(&path), &[])?;
        conn.initiate_response()?;
        ensure!(conn.status() == 200, "unduh_tidak_lengkap");
        let start = Instant::now();
        let mut bytes = vec![0; CHUNK_SIZE];
        for seq in 0..slot.total() {
            let len = CHUNK_SIZE.min(size - seq * CHUNK_SIZE);
            let block = &mut bytes[..len];
            let mut filled = 0;
            while filled < len {
                ensure!(start.elapsed() < DOWNLOAD_LIMIT, "unduh_tidak_lengkap");
                let n = conn.read(&mut block[filled..])?;
                ensure!(n != 0, "unduh_tidak_lengkap");
                filled += n;
            }
            ensure!(seq != 0 || block[0] == 0xe9, "manifes_tidak_sah");
            slot.put(seq, campaign.total, block, digest(block))?;
            received += 1;
            progress(shared, state, received, campaign.total);
            if received % 16 == 0 {
                report(&mut http, &campaign, state, state, received, None, uptime());
            }
        }
        ensure!(conn.read(&mut bytes[..1])? == 0, "manifes_tidak_sah");
        state = "VERIFYING";
        report(
            &mut http,
            &campaign,
            "DOWNLOADING",
            state,
            received,
            None,
            uptime(),
        );
        let store = EspNvs::<NvsDefault>::new(nvs.clone(), NVS_NS, true)?;
        store.set_str(KEY_PENDING, &serde_json::to_string(&campaign)?)?;
        if let Err(error) = slot.finish(expected) {
            let _ = store.remove(KEY_PENDING);
            return Err(error);
        }
        report(
            &mut http,
            &campaign,
            state,
            "READY_TO_BOOT",
            received,
            None,
            uptime(),
        );
        report(
            &mut http,
            &campaign,
            "READY_TO_BOOT",
            "REBOOTING",
            received,
            None,
            uptime(),
        );
        esp_idf_svc::hal::reset::restart();
    })();
    if let Err(e) = &outcome {
        let text = e.to_string();
        let reason = match text.as_str() {
            "versi_turun"
            | "ukuran_melebihi_slot"
            | "manifes_tidak_sah"
            | "hash_tidak_cocok"
            | "unduh_tidak_lengkap" => text.as_str(),
            _ if state == "DOWNLOADING" => "unduh_tidak_lengkap",
            _ => "tulis_flash_gagal",
        };
        report(
            &mut http,
            &campaign,
            state,
            "FAILED",
            received,
            Some(reason),
            uptime(),
        );
        progress(shared, "FAILED", received, campaign.total);
        shared.lock().unwrap().state = DevState::Idle;
    }
    outcome
}

fn version_code(version: &str) -> Option<[u32; 3]> {
    let mut fields = version
        .split_once('-')
        .map_or(version, |(base, _)| base)
        .split('.');
    let out = [
        fields.next()?.parse().ok()?,
        fields.next()?.parse().ok()?,
        fields.next()?.parse().ok()?,
    ];
    fields.next().is_none().then_some(out)
}

pub(crate) fn slot_name(partition: *const sys::esp_partition_t) -> String {
    if partition.is_null() {
        return "unknown".into();
    }
    // Slots come from the ESP-IDF partition table and have null-terminated labels.
    let name = unsafe { std::ffi::CStr::from_ptr((*partition).label.as_ptr()) }.to_string_lossy();
    match name.as_ref() {
        "ota_0" => "A".into(),
        "ota_1" => "B".into(),
        _ => name.into_owned(),
    }
}

fn encode(text: &str) -> String {
    text.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.') {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}
