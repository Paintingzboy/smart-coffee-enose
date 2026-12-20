//! Local D1 demonstration via the ESP32-S3's own Wi-Fi network.

mod model;
mod replay_d1;

use anyhow::{anyhow, Result};
use esp_idf_hal::{io::Write, peripherals::Peripherals};
use esp_idf_svc::{
    eventloop::EspSystemEventLoop,
    http::{
        server::{Configuration as HttpConfiguration, EspHttpServer},
        Method,
    },
    nvs::EspDefaultNvsPartition,
    wifi::{AccessPointConfiguration, AuthMethod, BlockingWifi, Configuration, EspWifi},
};
use std::{thread, time::Duration};

const SSID: &str = "CoffeeSense-D1";
const PASSWORD: &str = env!(
    "COFFEESENSE_AP_PASS",
    "Set COFFEESENSE_AP_PASS for the D1 access point"
);
const SAMPLES: &str = include_str!("d1_ap_demo_samples.txt");
const PAGE_START: &str = r#"<!doctype html>
<html lang="id"><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>CoffeeSense D1</title>
<style>
body{font:1rem/1.55 system-ui,sans-serif;max-width:36em;margin:3rem auto;padding:0 1rem;background:#f7f6f2;color:#172b20}
nav{display:flex;gap:.5rem;flex-wrap:wrap;margin:1.5rem 0}
nav a{display:inline-block;color:#fff;background:#285843;border-radius:6px;padding:.65rem 1rem;text-decoration:none}
output{display:block;background:#fff;padding:1rem;border-left:4px solid #285843}
</style>
<main><h1>CoffeeSense D1</h1>
<p>Pilih rekaman UCI untuk menjalankan inferensi di ESP32-S3.</p>
<nav aria-label="Pilih rekaman"><a href="/air">Air</a><a href="/etanol">Etanol</a><a href="/aseton">Aseton</a></nav>
"#;

fn main() -> Result<()> {
    esp_idf_svc::sys::link_patches();
    esp_idf_svc::log::EspLogger::initialize_default();
    if !(8..=63).contains(&PASSWORD.len()) || !PASSWORD.bytes().all(|b| (32..=126).contains(&b)) {
        return Err(anyhow!(
            "COFFEESENSE_AP_PASS harus 8-63 karakter ASCII yang dapat dicetak"
        ));
    }

    let p = Peripherals::take()?;
    let events = EspSystemEventLoop::take()?;
    let nvs = EspDefaultNvsPartition::take()?;
    let mut wifi = BlockingWifi::wrap(EspWifi::new(p.modem, events.clone(), Some(nvs))?, events)?;
    wifi.set_configuration(&Configuration::AccessPoint(AccessPointConfiguration {
        ssid: SSID
            .try_into()
            .map_err(|_| anyhow!("SSID terlalu panjang"))?,
        password: PASSWORD
            .try_into()
            .map_err(|_| anyhow!("Kata sandi terlalu panjang"))?,
        auth_method: AuthMethod::WPA2Personal,
        channel: 6,
        max_connections: 3,
        ..Default::default()
    }))?;
    wifi.start()?;
    wifi.wait_netif_up()?;
    let ip = wifi.wifi().ap_netif().get_ip_info()?.ip;

    let mut server = EspHttpServer::new(&HttpConfiguration {
        stack_size: 8192,
        ..Default::default()
    })?;
    server.fn_handler("/", Method::Get, |request| {
        request
            .into_ok_response()?
            .write_all(format!("{PAGE_START}</main>").as_bytes())
    })?;
    for (route, sample) in ["/air", "/etanol", "/aseton"]
        .into_iter()
        .zip(SAMPLES.lines())
    {
        server.fn_handler(route, Method::Get, move |request| {
            let details = replay_d1::serial_result(sample).ok().and_then(|line| {
                let mut fields = line.split(',');
                fields.next()?;
                Some(format!(
                    "<output>Sampel <b>{}</b><br>Prediksi <b>{}</b><br>Waktu inferensi {} ?s</output>",
                    fields.next()?, fields.next()?, fields.next()?,
                ))
            });
            let details = details.as_deref().unwrap_or("<p>Sampel gagal diproses.</p>");
            request.into_ok_response()?.write_all(format!("{PAGE_START}{details}</main>").as_bytes())
        })?;
    }
    log::info!("Access point {SSID} aktif. Buka http://{ip}/ dari HP.");
    loop {
        thread::sleep(Duration::from_secs(60));
    }
}
