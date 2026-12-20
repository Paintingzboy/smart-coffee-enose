//! Read-only BLE demo of the on-device D1 classifier.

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
                Property,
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
const SAMPLES: &str = include_str!("d1_ap_demo_samples.txt");

enum Event {
    Registered(u8),
    ServiceCreated(u16),
    CharacteristicAdded,
    ServiceStarted,
    AdvertisingConfigured,
    Disconnected,
    Failed(&'static str),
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
                ..
            } => Event::CharacteristicAdded,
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

    let mut samples = SAMPLE_UUIDS.into_iter().zip(SAMPLES.lines());
    let mut service_handle = None;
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
                7,
            )?,
            Event::ServiceCreated(handle) => {
                service_handle = Some(handle);
                let (uuid, sample) = samples
                    .next()
                    .ok_or_else(|| anyhow!("Tidak ada sampel D1"))?;
                add_sample(&gatt, handle, uuid, sample)?;
            }
            Event::CharacteristicAdded => {
                let handle = service_handle.ok_or_else(|| anyhow!("Layanan BLE belum dibuat"))?;
                if let Some((uuid, sample)) = samples.next() {
                    add_sample(&gatt, handle, uuid, sample)?;
                } else {
                    gatt.start_service(handle)?;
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
