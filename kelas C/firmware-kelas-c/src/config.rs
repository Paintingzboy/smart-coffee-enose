//! Konfigurasi firmware Kelas C (dashboard CoffeeSense). Semua nilai bisa ditimpa saat build
//! lewat environment variable, contoh (PowerShell):
//!
//!   $env:DEVICE_ID="ESP32-S3-DAQ02"; $env:WIFI_SSID="..."; $env:WIFI_PASS="..."; cargo build --release
//!
//! Bila variabel tidak diset, nilai default di bawah yang dipakai.

macro_rules! env_or {
    ($name:literal, $default:expr) => {
        match option_env!($name) {
            Some(v) => v,
            None => $default,
        }
    };
}

/// WiFi (WPA2-Personal, 2,4 GHz). Untuk WiFi tanpa password, kosongkan WIFI_PASS.
pub const WIFI_SSID: &str = env_or!("WIFI_SSID", "");
pub const WIFI_PASS: &str = env_or!("WIFI_PASS", "");

/// ID perangkat yang tampil di dashboard Kelas C. Board DAQ01 dipakai firmware Kelas A.
pub const DEVICE_ID: &str = env_or!("DEVICE_ID", "ESP32-S3-DAQ02");

/// Backend Kelas C (Azure App Service): heartbeat, perintah & ack (HTTP — backend Kelas C
/// hanya menyediakan jalur ini). Hasil sesi TIDAK lewat HTTP, hanya MQTT.
pub const SERVER_URL: &str = env_or!("SERVER_URL", "https://coffeesense-api-its-hnffhra3bgbrbwd9.indonesiacentral-01.azurewebsites.net");

/// Broker MQTT — harus sama dengan MQTT_HOST/MQTT_PORT di backend Kelas C.
/// Backend Kelas C hanya mendukung MQTT tanpa TLS (port 1883).
pub const MQTT_URL: &str = env_or!("MQTT_URL", "mqtt://broker.emqx.io:1883");
pub const MQTT_USERNAME: &str = env_or!("MQTT_USERNAME", "");
pub const MQTT_PASSWORD: &str = env_or!("MQTT_PASSWORD", "");
/// Hasil klasifikasi dikirim ke topik ini (= MQTT_TOPIC backend Kelas C).
pub const MQTT_TOPIC: &str = env_or!("MQTT_TOPIC", "coffee/telemetry");
/// Prefix topik perintah; backend publish ke "<prefix>/<DEVICE_ID>" (= MQTT_COMMAND_TOPIC default).
pub const MQTT_COMMAND_PREFIX: &str = env_or!("MQTT_COMMAND_PREFIX", "coffee/command");

/// OTA lewat ThingsBoard Cloud via MQTT (TLS 8883). TB_TOKEN = access token device ThingsBoard
/// untuk board ini (Entities → Devices → <device> → Copy access token). Kosong = OTA nonaktif.
pub const TB_MQTT_URL: &str = env_or!("TB_MQTT_URL", "mqtts://mqtt.eu.thingsboard.cloud:8883");
pub const TB_TOKEN: &str = env_or!("TB_TOKEN", "");
/// Ukuran potongan unduhan firmware lewat MQTT (byte).
pub const OTA_CHUNK: u32 = 2048;

/// Judul firmware = "Title" paket OTA di ThingsBoard. Sengaja BEDA dengan Kelas A
/// ("smart-coffee-enose") agar paket Kelas A tidak pernah terpasang di board ini, dan sebaliknya.
/// Versi diambil dari `version` di Cargo.toml — NAIKKAN setiap rilis OTA, dan isi versi yang
/// sama persis di ThingsBoard.
pub const FW_TITLE: &str = "smart-coffee-enose-kelas-c";
pub const FW_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Warm-up sensor MOS setelah boot (detik). SOP handbook menyarankan ≥30 menit per sesi;
/// nilai ini hanya batas minimum sebelum perekaman diizinkan.
pub const WARMUP_SECONDS: u64 = parse_u64(env_or!("WARMUP_S", "60"));

/// Satu sesi pengukuran = 500 detik @ 1 Hz (jendela baseline 0–60, response 60–400, late 400–500 s).
pub const DEFAULT_DURATION_S: u32 = 500;
pub const DEFAULT_PERIOD_MS: u32 = 1000;

/// Mulai sesi otomatis setiap N menit saat idle (0 = mati; sesi dimulai dengan tombol BOOT,
/// perintah "start" dari server, atau perintah serial START).
pub const AUTO_START_MIN: u64 = parse_u64(env_or!("AUTO_START_MIN", "0"));

/// Uji alur tanpa sensor terpasang ($env:ALLOW_MISSING_SENSORS="1"): sesi tetap berjalan walau
/// ADS1115 tidak terdeteksi; hasilnya ditandai validation_status=REJECT agar tidak masuk dataset.
pub const ALLOW_MISSING_SENSORS: bool = parse_u64(env_or!("ALLOW_MISSING_SENSORS", "0")) == 1;

/// Interval komunikasi.
pub const HEARTBEAT_MS: u64 = 5000;
/// Seberapa sering mengecek apakah backend sudah berlangganan MQTT (/api/status → mqtt.configured).
pub const SERVER_STATUS_S: u64 = 60;
/// Seberapa sering mengecek firmware baru saat idle (selain dorongan atribut ThingsBoard
/// dan perintah "check_ota").
pub const OTA_POLL_S: u64 = 600;

/// Pemetaan kolom gas dashboard Kelas C → kanal sensor (indeks 0..7 = S1..S8).
/// Nilai yang dikirim adalah TEGANGAN rata-rata jendela late (400–500 s) dalam volt,
/// BUKAN ppm — sensor MOS tidak dikalibrasi ke konsentrasi (handbook 8.3, 9.1).
///   co2  ← S4 MQ-135  (CO₂, CO, amonia)
///   nh3  ← S6 TGS2602 (amonia, VOC berbau)
///   voc  ← S8 TGS2620 (alkohol, uap pelarut)
///   c6h6 ← S1 MQ-3    (benzena, alkohol, aldehida)
pub const CH_CO2: usize = 3;
pub const CH_NH3: usize = 5;
pub const CH_VOC: usize = 7;
pub const CH_C6H6: usize = 0;

// Pin (didefinisikan langsung di main.rs karena tipe peripheral esp-idf-hal per pin):
//   I2C SDA = GPIO20, I2C SCL = GPIO21, DHT22 DATA = GPIO4, tombol BOOT = GPIO0

const fn parse_u64(s: &str) -> u64 {
    let b = s.as_bytes();
    let mut i = 0;
    let mut v = 0u64;
    while i < b.len() {
        assert!(b[i] >= b'0' && b[i] <= b'9', "nilai harus angka");
        v = v * 10 + (b[i] - b'0') as u64;
        i += 1;
    }
    v
}
