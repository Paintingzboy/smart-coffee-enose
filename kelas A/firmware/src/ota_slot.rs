//! Write a verified image to the inactive ESP-IDF OTA partition.
use anyhow::{bail, ensure, Result};
use esp_idf_svc::sys::{
    esp_ota_abort, esp_ota_begin, esp_ota_end, esp_ota_get_next_update_partition, esp_ota_handle_t,
    esp_ota_set_boot_partition, esp_ota_write_with_offset, esp_partition_read, esp_partition_t,
    EspError,
};
use sha2::{Digest, Sha256};

pub struct PassiveSlot {
    partition: *const esp_partition_t,
    handle: Option<esp_ota_handle_t>,
    size: usize,
    chunk_size: usize,
    received: Vec<Option<[u8; 32]>>,
}

impl PassiveSlot {
    pub fn begin(size: usize, chunk_size: usize) -> Result<Self> {
        ensure!(
            size > 0 && (256..=4096).contains(&chunk_size),
            "manifes_tidak_sah"
        );
        // ESP-IDF owns the returned partition descriptor for the app lifetime.
        let partition = unsafe { esp_ota_get_next_update_partition(std::ptr::null()) };
        ensure!(!partition.is_null(), "tulis_flash_gagal");
        ensure!(
            size <= unsafe { (*partition).size } as usize,
            "ukuran_melebihi_slot"
        );
        let mut handle = 0;
        // The partition is inactive. The returned OTA handle is owned by this value.
        unsafe { EspError::convert(esp_ota_begin(partition, size, &mut handle))? };
        Ok(Self {
            partition,
            handle: Some(handle),
            size,
            chunk_size,
            received: vec![None; size.div_ceil(chunk_size)],
        })
    }

    pub fn total(&self) -> usize {
        self.received.len()
    }

    pub fn received(&self) -> usize {
        self.received.iter().filter(|item| item.is_some()).count()
    }

    pub fn put(&mut self, seq: usize, total: usize, data: &[u8], expected: [u8; 32]) -> Result<()> {
        ensure!(total == self.total() && seq < total, "manifes_tidak_sah");
        let offset = seq * self.chunk_size;
        ensure!(
            data.len() == self.chunk_size.min(self.size - offset),
            "manifes_tidak_sah"
        );
        ensure!(digest(data) == expected, "hash_tidak_cocok");
        if let Some(previous) = self.received[seq] {
            ensure!(previous == expected, "hash_tidak_cocok");
            return Ok(());
        }
        let Some(handle) = self.handle else {
            bail!("tulis_flash_gagal")
        };
        // Sequence and chunk length were checked against the image and inactive partition.
        unsafe {
            EspError::convert(esp_ota_write_with_offset(
                handle,
                data.as_ptr().cast(),
                data.len(),
                offset as u32,
            ))?
        };
        self.received[seq] = Some(expected);
        Ok(())
    }

    pub fn verify(&self, wanted: [u8; 32]) -> Result<()> {
        ensure!(
            self.received.iter().all(Option::is_some),
            "unduh_tidak_lengkap"
        );
        let mut hash = Sha256::new();
        let mut buffer = vec![0u8; self.chunk_size];
        for offset in (0..self.size).step_by(self.chunk_size) {
            let length = self.chunk_size.min(self.size - offset);
            // The read is bounded by the image size and buffer capacity.
            unsafe {
                EspError::convert(esp_partition_read(
                    self.partition,
                    offset,
                    buffer.as_mut_ptr().cast(),
                    length,
                ))?
            };
            hash.update(&buffer[..length]);
        }
        let actual: [u8; 32] = hash.finalize().into();
        ensure!(wanted == actual, "hash_tidak_cocok");
        Ok(())
    }

    pub fn finish(mut self, expected: [u8; 32]) -> Result<()> {
        self.verify(expected)?;
        let Some(handle) = self.handle.take() else {
            bail!("tulis_flash_gagal")
        };
        // IDF validates the image before the boot selection changes.
        unsafe {
            EspError::convert(esp_ota_end(handle))?;
            EspError::convert(esp_ota_set_boot_partition(self.partition))?;
        }
        Ok(())
    }
}

impl Drop for PassiveSlot {
    fn drop(&mut self) {
        if let Some(handle) = self.handle.take() {
            // This handle has not been finalized.
            unsafe { esp_ota_abort(handle) };
        }
    }
}

pub fn digest(data: &[u8]) -> [u8; 32] {
    Sha256::digest(data).into()
}

pub fn decode_sha256(hex: &str) -> Option<[u8; 32]> {
    if hex.len() != 64 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut out = [0; 32];
    for (i, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(out)
}
