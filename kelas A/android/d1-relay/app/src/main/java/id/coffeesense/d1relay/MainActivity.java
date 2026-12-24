package id.coffeesense.d1relay;

import android.Manifest;
import android.app.Activity;
import android.bluetooth.*;
import android.bluetooth.le.*;
import android.content.pm.PackageManager;
import android.os.*;
import android.text.InputType;
import android.util.Log;
import android.view.View;
import android.widget.*;
import java.nio.charset.StandardCharsets;
import java.util.*;
import org.eclipse.paho.client.mqttv3.*;
import org.eclipse.paho.client.mqttv3.persist.MemoryPersistence;
import org.json.JSONObject;

public final class MainActivity extends Activity {
    private static final String BLE_LOG = "D1RelayBLE";
    private static final UUID SERVICE = UUID.fromString("08054a38-0d41-44ef-b709-c75e8b540100");
    private static final UUID[] VALUES = {
        UUID.fromString("08054a38-0d41-44ef-b709-c75e8b540101"),
        UUID.fromString("08054a38-0d41-44ef-b709-c75e8b540102"),
        UUID.fromString("08054a38-0d41-44ef-b709-c75e8b540103")
    };
    private static final UUID COMMAND = UUID.fromString("08054a38-0d41-44ef-b709-c75e8b540104");
    private static final String[] SAMPLES = {"uci-100", "uci-101", "uci-108"};
    private static final String BROKER = "ssl://mqtt.eu.thingsboard.cloud:8883";

    private final Handler handler = new Handler(Looper.getMainLooper());
    private final Button[] readButtons = new Button[3];
    private BluetoothLeScanner scanner;
    private BluetoothGatt gatt;
    private boolean reading;
    private int pendingSampleIndex = -1;
    private int readRetryCount = 0;
    private boolean reconnectAfterWrite = false;
    private int autoReadIndex = -1;
    private boolean publishing;
    private TextView bleStatus;
    private TextView resultView;
    private TextView mqttStatus;
    private EditText token;
    private Button send;
    private Reading readingToSend;

    private record Reading(String sample, String label, long inferenceUs) {}

    @Override
    public void onCreate(Bundle state) {
        super.onCreate(state);
        LinearLayout content = new LinearLayout(this);
        content.setOrientation(LinearLayout.VERTICAL);
        int gap = Math.round(20 * getResources().getDisplayMetrics().density);
        content.setPadding(gap, gap, gap, gap);
        TextView title = addText(content, "CoffeeSense D1 Relay");
        title.setTextSize(24);
        addText(content, "HP mengirim data dummy; ESP32 menjalankan inferensi; HP meneruskan hasil ke MQTT.");
        bleStatus = addText(content, "Bluetooth belum tersambung");
        addButton(content, "Cari ESP32 D1-BLE", view -> connect());
        String[] names = {"Air", "Etanol", "Aseton"};
        for (int i = 0; i < names.length; i++) {
            final int index = i;
            readButtons[i] = addButton(content, "Kirim data " + names[i] + " ke ESP32", view -> sendSample(index));
            readButtons[i].setEnabled(false);
        }
        resultView = addText(content, "");
        token = new EditText(this);
        token.setHint("Access token perangkat ThingsBoard EU");
        token.setSingleLine(true);
        token.setInputType(InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_VARIATION_PASSWORD);
        token.setSaveEnabled(false);
        content.addView(token);
        send = addButton(content, "Kirim MQTT", view -> publish());
        send.setEnabled(false);
        mqttStatus = addText(content, "");
        ScrollView scroll = new ScrollView(this);
        scroll.addView(content);
        setContentView(scroll);
    }

    private TextView addText(LinearLayout layout, String text) {
        TextView view = new TextView(this);
        view.setText(text);
        layout.addView(view);
        return view;
    }

    private Button addButton(LinearLayout layout, String text, View.OnClickListener action) {
        Button view = new Button(this);
        view.setText(text);
        view.setOnClickListener(action);
        layout.addView(view);
        return view;
    }

    private String[] permissions() {
        return Build.VERSION.SDK_INT >= 31
            ? new String[] {Manifest.permission.BLUETOOTH_SCAN, Manifest.permission.BLUETOOTH_CONNECT}
            : new String[] {Manifest.permission.ACCESS_FINE_LOCATION};
    }

    private void connect() {
        String[] needed = permissions();
        if (Arrays.stream(needed).anyMatch(p -> checkSelfPermission(p) != PackageManager.PERMISSION_GRANTED)) {
            requestPermissions(needed, 11);
            return;
        }
        BluetoothManager manager = getSystemService(BluetoothManager.class);
        BluetoothAdapter adapter = manager == null ? null : manager.getAdapter();
        if (adapter == null || !adapter.isEnabled()) {
            bleStatus.setText("Aktifkan Bluetooth di Android, lalu coba lagi.");
            return;
        }
        closeConnection();
        scanner = adapter.getBluetoothLeScanner();
        if (scanner == null) {
            bleStatus.setText("Pemindai BLE belum tersedia.");
            return;
        }
        bleStatus.setText("Mencari D1-BLE...");
        ScanFilter filter = new ScanFilter.Builder().setServiceUuid(new ParcelUuid(SERVICE)).build();
        ScanSettings settings = new ScanSettings.Builder()
            .setScanMode(ScanSettings.SCAN_MODE_LOW_LATENCY).build();
        scanner.startScan(Collections.singletonList(filter), settings, callback);
        handler.postDelayed(scanTimeout, 15000);
    }

    @Override
    public void onRequestPermissionsResult(int code, String[] permissions, int[] results) {
        super.onRequestPermissionsResult(code, permissions, results);
        if (code != 11) return;
        if (results.length != 0 && Arrays.stream(results).allMatch(r -> r == PackageManager.PERMISSION_GRANTED)) {
            connect();
        } else {
            bleStatus.setText("Izin Bluetooth diperlukan untuk membaca ESP32.");
        }
    }

    private final Runnable scanTimeout = () -> {
        stopScan();
        bleStatus.setText("D1-BLE belum ditemukan. Pastikan firmware BLE aktif.");
    };

    private final ScanCallback callback = new ScanCallback() {
        @Override
        public void onScanResult(int type, ScanResult result) {
            handler.post(() -> {
                if (scanner == null) return;
                stopScan();
                bleStatus.setText("Menyambungkan D1-BLE...");
                gatt = result.getDevice().connectGatt(
                    MainActivity.this, false, gattCallback, BluetoothDevice.TRANSPORT_LE);
                if (gatt == null) bleStatus.setText("Gagal membuka koneksi BLE.");
            });
        }

        @Override
        public void onScanFailed(int error) {
            handler.post(() -> {
                stopScan();
                bleStatus.setText("Pemindaian BLE gagal (" + error + ").");
            });
        }
    };

    private final BluetoothGattCallback gattCallback = new BluetoothGattCallback() {
        @Override
        public void onConnectionStateChange(BluetoothGatt connection, int status, int state) {
            handler.post(() -> {
                if (connection != gatt) return;
                if (status == BluetoothGatt.GATT_SUCCESS && state == BluetoothProfile.STATE_CONNECTED) {
                    if (!connection.discoverServices()) {
                        bleStatus.setText("Pencarian layanan D1 gagal dimulai.");
                    }
                } else {
                    Log.i(BLE_LOG, "Koneksi terputus status=" + status + " state=" + state);
                    closeConnection();
                    if (reconnectAfterWrite && autoReadIndex >= 0) {
                        bleStatus.setText("Data dikirim. Menyambung kembali untuk membaca hasil...");
                        handler.postDelayed(() -> connect(), 900);
                    } else {
                        bleStatus.setText("BLE terputus (" + status + ").");
                    }
                }
            });
        }

        @Override
        public void onServicesDiscovered(BluetoothGatt connection, int status) {
            handler.post(() -> {
                if (connection != gatt) return;
                BluetoothGattService service = connection.getService(SERVICE);
                boolean ready = status == BluetoothGatt.GATT_SUCCESS && service != null
                    && Arrays.stream(VALUES).allMatch(id -> service.getCharacteristic(id) != null)
                    && service.getCharacteristic(COMMAND) != null
                    && (service.getCharacteristic(COMMAND).getProperties()
                        & BluetoothGattCharacteristic.PROPERTY_WRITE) != 0;
                setReadEnabled(ready);
                if (ready) {
                    bleStatus.setText("ESP32 D1-BLE tersambung — siap menerima data");
                    if (reconnectAfterWrite && autoReadIndex >= 0) {
                        reconnectAfterWrite = false;
                        final int index = autoReadIndex;
                        autoReadIndex = -1;
                        handler.postDelayed(() -> readResult(index), 500);
                    }
                } else {
                    bleStatus.setText("Layanan sampel D1 tidak lengkap.");
                }
            });
        }

        @Override
        public void onCharacteristicRead(BluetoothGatt connection, BluetoothGattCharacteristic ch,
                                         byte[] value, int status) {
            finishRead(connection, ch.getUuid(), value, status);
        }

        @Override
        public void onCharacteristicWrite(BluetoothGatt connection,
                                          BluetoothGattCharacteristic ch,
                                          int status) {
            handler.post(() -> {
                if (connection != gatt || ch.getUuid().compareTo(COMMAND) != 0) return;
                Log.i(BLE_LOG, "Write callback status=" + status);
                if (status != BluetoothGatt.GATT_SUCCESS) {
                    reading = false;
                    setReadEnabled(true);
                    resultView.setText("ESP32 menolak data dummy.");
                    return;
                }
                int index = pendingSampleIndex;
                pendingSampleIndex = -1;
                if (index >= 0) {
                    reconnectAfterWrite = true;
                    autoReadIndex = index;
                    resultView.setText("Data dikirim ke ESP32. Menunggu pemutusan dan penyambungan ulang...");
                }
            });
        }

        @Override
        @SuppressWarnings("deprecation")
        public void onCharacteristicRead(BluetoothGatt connection, BluetoothGattCharacteristic ch, int status) {
            if (Build.VERSION.SDK_INT < 33) finishRead(connection, ch.getUuid(), ch.getValue(), status);
        }
    };

    @SuppressWarnings("deprecation")
    private void sendSample(int index) {
        if (gatt == null || reading) return;
        BluetoothGattService service = gatt.getService(SERVICE);
        if (service == null) return;
        BluetoothGattCharacteristic command = service.getCharacteristic(COMMAND);
        if (command == null) return;
        pendingSampleIndex = index;
        readRetryCount = 0;
        reading = true;
        readingToSend = null;
        resultView.setText("Mengirim data " + SAMPLES[index] + " ke ESP32...");
        setReadEnabled(false);
        send.setEnabled(false);
        byte[] value = SAMPLES[index].getBytes(StandardCharsets.UTF_8);
        boolean started;
        if (Build.VERSION.SDK_INT >= 33) {
            started = gatt.writeCharacteristic(command, value, BluetoothGattCharacteristic.WRITE_TYPE_DEFAULT) == BluetoothStatusCodes.SUCCESS;
        } else {
            command.setValue(value);
            started = gatt.writeCharacteristic(command);
        }
        if (!started) {
            reading = false;
            pendingSampleIndex = -1;
            setReadEnabled(true);
            resultView.setText("Pengiriman data ke ESP32 gagal dimulai.");
        }
    }

    @SuppressWarnings("deprecation")
    private void readResult(int index) {
        if (gatt == null) return;
        BluetoothGattService service = gatt.getService(SERVICE);
        if (service == null) return;
        BluetoothGattCharacteristic ch = service.getCharacteristic(VALUES[index]);
        if (ch == null) return;
        reading = gatt.readCharacteristic(ch);
        if (reading) {
            readingToSend = null;
            resultView.setText("Membaca...");
            setReadEnabled(false);
            send.setEnabled(false);
        } else {
            resultView.setText("Pembacaan BLE gagal dimulai.");
        }
    }

    private void finishRead(BluetoothGatt connection, UUID uuid, byte[] value, int status) {
        handler.post(() -> {
            if (connection != gatt) return;
            reading = false;
            setReadEnabled(true);
            int index = Arrays.asList(VALUES).indexOf(uuid);
            if (status != BluetoothGatt.GATT_SUCCESS || value == null || index < 0) {
                Log.i(BLE_LOG, "Read gagal status=" + status + " index=" + index + " bytes=" + (value == null ? -1 : value.length));
                if (connection == gatt && index >= 0 && readRetryCount < 3) {
                    readRetryCount++;
                    final int retryIndex = index;
                    handler.postDelayed(() -> {
                        reading = false;
                        readResult(retryIndex);
                    }, 250);
                    return;
                }
                readRetryCount = 0;
                resultView.setText("Pembacaan BLE gagal (" + status + ").");
                return;
            }
            readRetryCount = 0;
            try {
                String[] fields = new String(value, StandardCharsets.UTF_8).split(",", -1);
                if (fields.length != 2 || !fields[0].matches("[a-z0-9.\\-]{1,16}")) {
                    throw new IllegalArgumentException();
                }
                long micros = Long.parseLong(fields[1]);
                if (micros < 0) throw new IllegalArgumentException();
                readingToSend = new Reading(SAMPLES[index], fields[0], micros);
                resultView.setText(SAMPLES[index] + " / " + fields[0] + " / " + micros + " us");
                send.setEnabled(!publishing);
                if (!token.getText().toString().trim().isEmpty()) {
                    publish();
                }
            } catch (IllegalArgumentException invalid) {
                resultView.setText("Format hasil ESP32 tidak cocok.");
            }
        });
    }

    private void publish() {
        Reading sample = readingToSend;
        String credential = token.getText().toString().trim();
        if (sample == null || publishing) return;
        if (credential.isEmpty()) {
            mqttStatus.setText("Isi access token ThingsBoard perangkat uji.");
            return;
        }
        publishing = true;
        send.setEnabled(false);
        mqttStatus.setText("Mengirim ke ThingsBoard EU...");
        new Thread(() -> {
            String status;
            try {
                publishSample(sample, credential);
                status = "ThingsBoard menerima publikasi MQTT QoS 1.";
            } catch (MqttException error) {
                status = "MQTT gagal (kode " + error.getReasonCode() + "). Cek token dan internet HP.";
            } catch (Exception error) {
                status = "Gagal menyiapkan publikasi MQTT.";
            }
            final String message = status;
            handler.post(() -> {
                publishing = false;
                if (!isDestroyed()) {
                    mqttStatus.setText(message);
                    send.setEnabled(readingToSend != null);
                }
            });
        }, "d1-mqtt").start();
    }

    private static void publishSample(Reading sample, String credential) throws Exception {
        MqttClient client = new MqttClient(BROKER, MqttClient.generateClientId(), new MemoryPersistence());
        try {
            MqttConnectOptions options = new MqttConnectOptions();
            options.setUserName(credential);
            options.setMqttVersion(MqttConnectOptions.MQTT_VERSION_3_1_1);
            options.setConnectionTimeout(8);
            options.setHttpsHostnameVerificationEnabled(true);
            client.setTimeToWait(8000);
            JSONObject json = new JSONObject()
                .put("d1_sample_id", sample.sample())
                .put("d1_label", sample.label())
                .put("d1_inference_us", sample.inferenceUs())
                .put("d1_source", "uci_replay_ble_phone_to_esp");
            client.connect(options);
            client.publish("v1/devices/me/telemetry", json.toString().getBytes(StandardCharsets.UTF_8), 1, false);
            client.disconnect();
        } finally {
            if (client.isConnected()) client.disconnectForcibly(0, 1000);
            client.close();
        }
    }

    private void setReadEnabled(boolean enabled) {
        for (Button button : readButtons) button.setEnabled(enabled);
    }

    private void stopScan() {
        handler.removeCallbacks(scanTimeout);
        if (scanner != null) {
            scanner.stopScan(callback);
            scanner = null;
        }
    }

    private void closeConnection() {
        stopScan();
        if (gatt != null) {
            BluetoothGatt previous = gatt;
            gatt = null;
            previous.close();
        }
        reading = false;
        setReadEnabled(false);
    }

    @Override
    protected void onDestroy() {
        closeConnection();
        handler.removeCallbacksAndMessages(null);
        super.onDestroy();
    }
}
