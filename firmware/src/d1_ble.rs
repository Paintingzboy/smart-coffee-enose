//! Bidirectional BLE demo of the on-device D1 classifier.
//! The phone sends a D1 sample ID; ESP32 runs inference and returns the result.

mod model;
mod replay_d1;

use anyhow::{anyhow, ensure, Result};
use esp_idf_hal::peripherals::Peripherals;
use esp_idf_svc::{
    bt::{
        ble::{
            gap::{AdvConfiguration, BleGapEvent, EspBleGap},
            gatt::{
                server::{EspGatts, GattsEvent},
                AutoResponse, GattCharacteristic, GattId, GattServiceId, GattStatus, Permission,
                Property, GattInterface, Handle,
            },
        },
        Ble, BtDriver, BtUuid,
    },
    nvs::EspDefaultNvsPartition,
};
use std::sync::{mpsc, Arc};

const NAME: &str = "D1-BLE";
const SERVICE: u128 = 0x08054a38_0d41_44ef_b709_c75e8b540100;
const SAMPLE_UUIDS: [u128; 3] = [SERVICE + 1, SERVICE + 2, SERVICE + 3];
const COMMAND_UUID: u128 = SERVICE + 4;
const SAMPLES: &str = include_str!("d1_ap_demo_samples.txt");

enum Event {
    Registered(u8),
    ServiceCreated(u16),
    ServiceStarted,
    AdvertisingConfigured,
    Disconnected,
    Failed(&'static str),
    Write {
        interface: GattInterface,
        conn_id: u16,
        trans_id: u32,
        handle: Handle,
        need_rsp: bool,
        value: Vec<u8>,
    },
    CharacteristicAdded {
        attr_handle: Handle,
        char_uuid: BtUuid,
    },
}

fn main() -> Result<()> {
    esp_idf_svc::sys::link_patches();
    esp_idf_svc::log::EspLogger::initialize_default();
    let p = Peripherals::take()?;
    let nvs = EspDefaultNvsPartition::take()?;
    let driver = Arc::new(BtDriver::<Ble>::new(p.modem, Some(nvs))?);
    let gap = EspBleGap::new(driver.clone())?;
    let gatt = EspGatts::new(driver)?;

    let (tx, rx) = mpsc::channel();
    let gap_tx = tx.clone();
    gap.subscribe(move |event| {
        if let BleGapEvent::AdvertisingConfigured(status) = event {
            let result = if status as u32 == 0 {
                Event::AdvertisingConfigured
            } else {
                Event::Failed("konfigurasi iklan BLE")
            };
            let _ = gap_tx.send(result);
        }
    })?;
    gatt.subscribe(move |(interface, event)| {
        let result = match event {
            GattsEvent::ServiceRegistered {
                status: GattStatus::Ok,
                ..
            } => Event::Registered(interface),
            GattsEvent::ServiceCreated {
                status: GattStatus::Ok,
                service_handle,
                ..
            } => Event::ServiceCreated(service_handle),
            GattsEvent::CharacteristicAdded {
                status: GattStatus::Ok,
                attr_handle,
                char_uuid,
                ..
            } => Event::CharacteristicAdded { attr_handle, char_uuid },
            GattsEvent::Write {
                conn_id,
                trans_id,
                handle,
                need_rsp,
                value,
                ..
            } => Event::Write {
                interface,
                conn_id,
                trans_id,
                handle,
                need_rsp,
                value: value.to_vec(),
            },
            GattsEvent::ServiceStarted {
                status: GattStatus::Ok,
                ..
            } => Event::ServiceStarted,
            GattsEvent::PeerDisconnected { .. } => Event::Disconnected,
            GattsEvent::ServiceRegistered { .. }
            | GattsEvent::ServiceCreated { .. }
            | GattsEvent::CharacteristicAdded { .. }
            | GattsEvent::ServiceStarted { .. } => Event::Failed("registrasi layanan BLE"),
            _ => return,
        };
        let _ = tx.send(result);
    })?;

    let mut service_handle = None;
    let mut result_handles = [None::<Handle>; 3];
    let mut command_handle = None::<Handle>;
    let mut next_result = 0usize;
    let mut started = false;
    let mut adv_configured = false;
    gap.set_device_name(NAME)?;
    gap.set_adv_conf(&AdvConfiguration {
        include_name: true,
        service_uuid: Some(BtUuid::uuid128(SERVICE)),
        flag: 0x06,
        ..Default::default()
    })?;
    gatt.register_app(0)?;

    loop {
        match rx.recv()? {
            Event::Registered(interface) => gatt.create_service(
                interface,
                &GattServiceId {
                    id: GattId {
                        uuid: BtUuid::uuid128(SERVICE),
                        inst_id: 0,
                    },
                    is_primary: true,
                },
                10, // 1 layanan + 4 karakteristik x 2 handle = 9
            )?,
            Event::ServiceCreated(handle) => {
                service_handle = Some(handle);
                let sample = SAMPLES.lines().next().ok_or_else(|| anyhow!("Tidak ada sampel D1"))?;
                add_sample(&gatt, handle, SAMPLE_UUIDS[0], sample)?;
            }
            Event::CharacteristicAdded { attr_handle, char_uuid } => {
                let handle = service_handle.ok_or_else(|| anyhow!("Layanan BLE belum dibuat"))?;
                for (index, uuid) in SAMPLE_UUIDS.iter().enumerate() {
                    if char_uuid == BtUuid::uuid128(*uuid) {
                        result_handles[index] = Some(attr_handle);
                        if next_result == index {
                            next_result += 1;
                        }
                        break;
                    }
                }
                if char_uuid == BtUuid::uuid128(COMMAND_UUID) {
                    command_handle = Some(attr_handle);
                    gatt.start_service(handle)?;
                } else {
                    if next_result < 3 {
                        let sample = SAMPLES.lines().nth(next_result)
                            .ok_or_else(|| anyhow!("Tidak ada sampel D1"))?;
                        add_sample(&gatt, handle, SAMPLE_UUIDS[next_result], sample)?;
                    } else if command_handle.is_none() {
                        add_command(&gatt, handle)?;
                    }
                }
            }
            Event::Write { interface, conn_id, trans_id, handle, need_rsp, value } => {
                if command_handle != Some(handle) {
                    if need_rsp {
                        let _ = gatt.send_response(interface, conn_id, trans_id, GattStatus::InvalidPdu, None);
                    }
                    continue;
                }

                let sample_id = String::from_utf8(value).unwrap_or_default();
                let found = SAMPLES.lines().enumerate().find(|(_, line)| {
                    line.split_once('|').is_some_and(|(id, _)| id == sample_id)
                });
                let (index, line) = match found {
                    Some(found) => found,
                    None => {
                        if need_rsp {
                            let _ = gatt.send_response(interface, conn_id, trans_id, GattStatus::InvalidPdu, None);
                        }
                        continue;
                    }
                };
                let (id, features) = line.split_once('|').ok_or_else(|| anyhow!("Sampel D1 rusak"))?;
                let output = replay_d1::serial_result(&format!("D1|{id}|{features}"))
                    .map_err(|err| anyhow!("{err}"))?;
                let fields: Vec<_> = output.split(',').collect();
                if fields.len() < 4 {
                    if need_rsp {
                        let _ = gatt.send_response(interface, conn_id, trans_id, GattStatus::InvalidPdu, None);
                    }
                    continue;
                }
                let value = format!("{},{}", fields[2], fields[3]);
                if let Some(result_handle) = result_handles[index] {
                    gatt.set_attr(result_handle, value.as_bytes())?;
                    log::info!("D1 BLE: {id} diproses di ESP32 sebagai {}", fields[2]);
                }
                if need_rsp {
                    let _ = gatt.send_response(interface, conn_id, trans_id, GattStatus::Ok, None);
                }
            }
            Event::ServiceStarted => {
                started = true;
                if adv_configured {
                    gap.start_advertising()?;
                    log::info!("BLE {NAME} siap. Baca tiga karakteristik sampel D1.");
                }
            }
            Event::AdvertisingConfigured => {
                adv_configured = true;
                if started {
                    gap.start_advertising()?;
                    log::info!("BLE {NAME} siap. Baca tiga karakteristik sampel D1.");
                }
            }
            Event::Disconnected => gap.start_advertising()?,
            Event::Failed(stage) => return Err(anyhow!("Gagal: {stage}")),
        }
    }
}

fn add_sample<'a>(
    gatt: &EspGatts<'a, Ble, Arc<BtDriver<'a, Ble>>>,
    handle: u16,
    uuid: u128,
    sample: &str,
) -> Result<()> {
    let line = replay_d1::serial_result(sample).map_err(|err| anyhow!("{err}"))?;
    let fields: Vec<_> = line.split(',').collect();
    let value = format!("{},{}", fields[2], fields[3]);
    ensure!(
        value.len() <= 22,
        "Hasil terlalu panjang untuk pembacaan BLE awal"
    );
    gatt.add_characteristic(
        handle,
        &GattCharacteristic::new(
            BtUuid::uuid128(uuid),
            Permission::Read.into(),
            Property::Read.into(),
            22,
            AutoResponse::ByGatt,
        ),
        value.as_bytes(),
    )?;
    Ok(())
}

fn add_command<'a>(
    gatt: &EspGatts<'a, Ble, Arc<BtDriver<'a, Ble>>>,
    handle: u16,
) -> Result<()> {
    gatt.add_characteristic(
        handle,
        &GattCharacteristic::new(
            BtUuid::uuid128(COMMAND_UUID),
            Permission::Write.into(),
            Property::Write.into(),
            64,
            AutoResponse::ByGatt,
        ),
        b"uci-100",
    )?;
    Ok(())
}
