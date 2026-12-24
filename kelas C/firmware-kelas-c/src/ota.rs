//! OTA firmware dari ThingsBoard Cloud lewat MQTT (lihat tb.rs).
//!
//! 1. Minta shared attributes fw_title/fw_version/fw_size/fw_checksum (paket yang di-assign
//!    ke device ini di ThingsBoard).
//! 2. Bila fw_title = FW_TITLE dan fw_version ≠ FW_VERSION → unduh per potongan OTA_CHUNK byte,
//!    tulis ke partisi OTA sambil menghitung SHA-256, bandingkan dengan fw_checksum, restart.
//! 3. Lapor telemetry fw_state ke ThingsBoard: DOWNLOADING → DOWNLOADED → VERIFIED → UPDATING →
//!    (restart) → UPDATED / FAILED. Progres juga tampil di heartbeat dashboard Kelas C (field `ota`).
//!
//! CONFIG_BOOTLOADER_APP_ROLLBACK_ENABLE=y: image baru harus "dikonfirmasi" (confirm_boot) setelah
//! heartbeat pertama sukses. Bila versi yang berjalan setelah update tidak sama dengan versi paket
//! (salah isi versi di ThingsBoard), versi itu dilewati agar tidak update berulang.

use crate::config::*;
use crate::shared::{DevState, SharedRef};
use crate::tb::Tb;
use anyhow::{anyhow, bail, Context, Result};
use esp_idf_svc::{
    nvs::{EspDefaultNvsPartition, EspNvs, NvsDefault},
    ota::{EspOta, SlotState},
};
use log::*;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::time::Duration;

const NVS_NS: &str = "enose_c";
/// Versi yang sedang dipasang (diperiksa setelah restart).
const KEY_TARGET: &str = "ota_target";
/// Versi paket yang dilewati karena isi binernya tidak sesuai label versi.
const KEY_SKIP: &str = "ota_skip";

fn set_progress(shared: &SharedRef, state: &str, progress: f32, msg: &str) {
    let mut s = shared.lock().unwrap();
    s.ota_state = state.into();
    s.ota_progress = progress;
    s.ota_message = Some(msg.into());
}

fn nvs_get(nvs: &EspDefaultNvsPartition, key: &str) -> Option<String> {
    let n = EspNvs::<NvsDefault>::new(nvs.clone(), NVS_NS, true).ok()?;
    let mut buf = [0u8; 40];
    n.get_str(key, &mut buf).ok().flatten().map(str::to_string)
}

fn nvs_set(nvs: &EspDefaultNvsPartition, key: &str, val: Option<&str>) {
    if let Ok(n) = EspNvs::<NvsDefault>::new(nvs.clone(), NVS_NS, true) {
        let _ = match val {
            Some(v) => n.set_str(key, v).map(|_| ()),
            None => n.remove(key).map(|_| ()),
        };
    }
}

/// Dipanggil sekali setelah heartbeat pertama sukses. Mengembalikan telemetry ThingsBoard
/// (versi berjalan + hasil OTA sebelumnya) untuk dikirim begitu ThingsBoard tersambung.
pub fn confirm_boot(nvs: &EspDefaultNvsPartition, shared: &SharedRef) -> Value {
    if let Ok(mut ota) = EspOta::new() {
        if let Ok(slot) = ota.get_running_slot() {
            if slot.state != SlotState::Valid && slot.state != SlotState::Factory {
                match ota.mark_running_slot_valid() {
                    Ok(_) => info!("OTA: firmware v{FW_VERSION} dikonfirmasi valid"),
                    Err(e) => warn!("OTA: gagal menandai slot valid: {e}"),
                }
            }
        }
    }
    let mut t = json!({ "current_fw_title": FW_TITLE, "current_fw_version": FW_VERSION });
    match nvs_get(nvs, KEY_TARGET) {
        Some(v) if v == FW_VERSION => {
            set_progress(shared, "UPDATED", 1.0, &format!("Berhasil diperbarui ke v{FW_VERSION}"));
            t["fw_state"] = json!("UPDATED");
            nvs_set(nvs, KEY_SKIP, None);
        }
        Some(v) => {
            let msg = format!("Paket versi '{v}' berisi firmware v{FW_VERSION} — version di Cargo.toml harus sama dengan Version di ThingsBoard. Paket dilewati.");
            warn!("OTA: {msg}");
            set_progress(shared, "FAILED", 0.0, &msg);
            t["fw_state"] = json!("FAILED");
            t["fw_error"] = json!(msg);
            nvs_set(nvs, KEY_SKIP, Some(&v));
        }
        None => {}
    }
    nvs_set(nvs, KEY_TARGET, None);
    t
}

/// Periksa paket yang di-assign di ThingsBoard; unduh & pasang bila ada versi lain.
pub fn check_and_update(shared: &SharedRef, nvs: &EspDefaultNvsPartition, tb: &mut Tb) -> Result<()> {
    let Some(fw) = tb.fw_info()? else {
        return Ok(()); // belum ada firmware di-assign
    };
    if fw.title != FW_TITLE {
        warn!("OTA diabaikan: Title paket '{}' ≠ '{FW_TITLE}' (paket untuk firmware lain?)", fw.title);
        return Ok(());
    }
    if fw.version == FW_VERSION || nvs_get(nvs, KEY_SKIP).as_deref() == Some(fw.version.as_str()) {
        return Ok(());
    }
    if fw.size == 0 {
        bail!("ukuran paket (fw_size) tidak diketahui");
    }
    info!("OTA: versi baru {} ({} byte), berjalan v{FW_VERSION}", fw.version, fw.size);

    shared.lock().unwrap().state = DevState::Ota;
    let result = download_and_flash(shared, tb, &fw.version, fw.size, &fw.checksum, &fw.algo, nvs);
    if let Err(e) = &result {
        error!("OTA gagal: {e:#}");
        set_progress(shared, "FAILED", 0.0, &format!("{e:#}"));
        tb.telemetry(json!({ "fw_state": "FAILED", "fw_error": format!("{e:#}") }));
        shared.lock().unwrap().state = DevState::Idle;
    }
    result
}

fn download_and_flash(shared: &SharedRef, tb: &mut Tb, version: &str, size: u64, checksum: &str, algo: &str, nvs: &EspDefaultNvsPartition) -> Result<()> {
    tb.telemetry(json!({ "current_fw_title": FW_TITLE, "current_fw_version": FW_VERSION,
                         "target_fw_title": FW_TITLE, "target_fw_version": version, "fw_state": "DOWNLOADING" }));
    set_progress(shared, "DOWNLOADING", 0.0, &format!("Mengunduh v{version} lewat MQTT"));

    let mut ota = EspOta::new().context("EspOta")?;
    let mut update = ota.initiate_update().context("initiate_update")?;
    let rid = tb.new_request_id();
    let chunks = size.div_ceil(OTA_CHUNK as u64) as u32;
    let mut hasher = Sha256::new();
    let mut got: u64 = 0;
    let dl: Result<()> = (|| {
        for n in 0..chunks {
            let data = tb.fetch_chunk(rid, n)?;
            if data.is_empty() {
                bail!("potongan {n} kosong (paket terpotong di server?)");
            }
            if n == 0 && data[0] != 0xE9 {
                bail!("bukan image ESP32 (magic byte salah) — unggah file hasil espflash save-image");
            }
            update.write(&data)?;
            hasher.update(&data);
            got += data.len() as u64;
            if n % 32 == 0 {
                set_progress(shared, "DOWNLOADING", got as f32 / size as f32 * 0.8, &format!("{} / {} KB", got / 1024, size / 1024));
            }
        }
        if got != size {
            bail!("ukuran tidak cocok: {got} dari {size} byte");
        }
        Ok(())
    })();
    if let Err(e) = dl {
        let _ = update.abort();
        return Err(e);
    }
    tb.telemetry(json!({ "fw_state": "DOWNLOADED" }));
    set_progress(shared, "DOWNLOADED", 0.85, "Memverifikasi checksum");

    let digest: String = hasher.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if algo.eq_ignore_ascii_case("SHA256") && !checksum.is_empty() && digest != checksum {
        let _ = update.abort();
        return Err(anyhow!("checksum SHA-256 tidak cocok"));
    }
    tb.telemetry(json!({ "fw_state": "VERIFIED" }));
    tb.telemetry(json!({ "fw_state": "UPDATING" }));
    set_progress(shared, "UPDATING", 0.95, "Menulis partisi & restart");

    nvs_set(nvs, KEY_TARGET, Some(version));
    update.complete().context("finalisasi OTA")?;
    info!("OTA selesai — restart ke v{version}");
    std::thread::sleep(Duration::from_millis(800)); // beri waktu telemetry UPDATING terkirim
    esp_idf_svc::hal::reset::restart();
}
