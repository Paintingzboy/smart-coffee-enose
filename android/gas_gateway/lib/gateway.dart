import 'dart:async';
import 'dart:convert';
import 'dart:io';
import 'dart:math';

import 'package:flutter/foundation.dart';
import 'package:flutter_blue_plus/flutter_blue_plus.dart';
import 'package:mqtt_client/mqtt_client.dart';
import 'package:mqtt_client/mqtt_server_client.dart';
import 'package:path_provider/path_provider.dart';
import 'package:permission_handler/permission_handler.dart';

final _service = Guid('08054a38-0d41-44ef-b709-c75e8b540100');
final _input = Guid('08054a38-0d41-44ef-b709-c75e8b540105');
final _output = Guid('08054a38-0d41-44ef-b709-c75e8b540106');

class GasGateway extends ChangeNotifier {
  BluetoothDevice? _device;
  BluetoothCharacteristic? _inputChar;
  BluetoothCharacteristic? _outputChar;
  StreamSubscription<BluetoothConnectionState>? _connection;
  final List<String> _pending = [];
  File? _file;
  bool _closed = false;
  bool busy = false;
  bool publishing = false;
  bool broker = false;
  int sent = 0;
  String log = 'Siap menghubungkan gateway';
  Map<String, dynamic>? latest;

  bool get connected =>
      _device?.isConnected == true && _inputChar != null && _outputChar != null;
  int get queued => _pending.length;

  Future<void> load() async {
    final directory = await getApplicationSupportDirectory();
    final file = File(
      [directory.path, 'd1-outbox.json'].join(Platform.pathSeparator),
    );
    if (await file.exists()) {
      final saved =
          jsonDecode(await file.readAsString()) as Map<String, dynamic>;
      _pending.addAll((saved['pending'] as List).cast<String>());
      sent = saved['sent'] as int;
    }
    _file = file;
    _update('Antrean lokal dimuat');
  }

  void _update(String value) {
    log = value;
    if (!_closed) notifyListeners();
  }

  Future<void> connect() async {
    if (busy || connected) return;
    busy = true;
    _update('Mencari ESP32-S3');
    BluetoothDevice? candidate;
    try {
      final permissions = await [
        Permission.bluetoothScan,
        Permission.bluetoothConnect,
      ].request();
      if (permissions.values.any((p) => !p.isGranted)) {
        throw const FormatException(
          'Izinkan Perangkat sekitar di pengaturan Android',
        );
      }
      if (await FlutterBluePlus.adapterState
              .where((s) => s != BluetoothAdapterState.unknown)
              .first
              .timeout(const Duration(seconds: 5)) !=
          BluetoothAdapterState.on) {
        throw const FormatException('Aktifkan Bluetooth di HP');
      }
      try {
        await FlutterBluePlus.startScan(
          withServices: [_service],
          timeout: const Duration(seconds: 12),
        );
        candidate =
            (await FlutterBluePlus.scanResults
                    .where((results) => results.isNotEmpty)
                    .first
                    .timeout(const Duration(seconds: 12)))
                .first
                .device;
      } finally {
        await FlutterBluePlus.stopScan();
      }
      await candidate.connect(mtu: 185, timeout: const Duration(seconds: 12));
      final services = await candidate.discoverServices();
      final chars = services
          .firstWhere((s) => s.uuid == _service)
          .characteristics;
      _inputChar = chars.firstWhere((c) => c.uuid == _input);
      _outputChar = chars.firstWhere((c) => c.uuid == _output);
      _device = candidate;
      await _connection?.cancel();
      _connection = candidate.connectionState.listen((state) {
        if (state == BluetoothConnectionState.disconnected) {
          _inputChar = null;
          _outputChar = null;
          _update('Bluetooth terputus');
        }
      });
      _update('ESP32-S3 terhubung lewat BLE');
    } catch (error) {
      await candidate?.disconnect();
      _update(
        error is FormatException
            ? error.message
            : 'Layanan D1 tidak siap. Cek Bluetooth dan firmware gateway.',
      );
    } finally {
      busy = false;
      if (!_closed) notifyListeners();
    }
  }

  Future<void> infer({
    required bool live,
    required bool synthetic,
    required String? sample,
    required List<double>? values,
    required String token,
  }) async {
    if (!connected || busy || publishing || _file == null) return;
    if (_pending.length >= 100) {
      _update('Antrean penuh. Kirim pesan tertunda dahulu.');
      return;
    }
    final input = _inputChar!;
    final output = _outputChar!;
    final device = _device!;
    busy = true;
    _update('Mengirim fitur ke ESP32');
    try {
      final id = _nonce();
      final timestamp = DateTime.now().toUtc().toIso8601String();
      final mode = live ? 'live' : 'replay';
      final body = utf8.encode(
        jsonEncode({
          'id': id,
          'mode': mode,
          'synthetic': synthetic,
          'sample': sample,
          'values': values?.map((v) => v.toString()).toList(),
        }),
      );
      if (body.length > 16384) {
        throw const FormatException('Ukuran fitur melebihi batas BLE');
      }
      final size = min(240, max(1, device.mtuNow - 4));
      await input.write([0], withoutResponse: false);
      for (var start = 0; start < body.length; start += size) {
        final end = min(start + size, body.length);
        await input.write([
          end == body.length ? 2 : 1,
          ...body.sublist(start, end),
        ], withoutResponse: false);
      }
      final answer =
          jsonDecode(utf8.decode(await output.read())) as Map<String, dynamic>;
      if (answer['error'] case final String error) throw FormatException(error);
      if (answer['id'] != id ||
          answer['mode'] != mode ||
          answer['synthetic'] != synthetic ||
          answer['device'] is! String ||
          answer['label'] is! String ||
          answer['scores'] is! List ||
          answer['ix'] is! int) {
        throw const FormatException(
          'Balasan ESP32 tidak cocok dengan permintaan',
        );
      }
      final message = <String, dynamic>{
        'schema_version': '1.0',
        'device_id': answer['device'],
        'msg_id': id,
        'ts': timestamp,
        'ts_sync': false,
        'uptime_ms': answer['up'],
        'fw_version': answer['fw'],
        'mode': mode,
        'synthetic': synthetic,
        'model_id': answer['model'],
        'model_sha256': answer['sha'],
        'tugas': 'klasifikasi',
        'label': answer['label'],
        'label_idx': answer['ix'],
        'skor': (answer['scores'] as List)
            .map((v) => (v as int) / 1000000)
            .toList(),
        'nilai': null,
        'nilai_satuan': null,
        'latensi_inferensi_us': answer['us'],
        'sumber_cuplikan': answer['sample'],
      };
      latest = message;
      final stored = jsonEncode(message);
      await _save([..._pending, stored], sent);
      _pending.add(stored);
      _update('Balasan ESP32 diterima; pesan masuk antrean');
    } catch (error) {
      _update(
        error is FormatException
            ? error.message
            : 'Pembacaan BLE atau penyimpanan tidak berhasil',
      );
    } finally {
      busy = false;
      if (!_closed) notifyListeners();
    }
    if (token.isNotEmpty) await flush(token);
  }

  /// Denyut status: memberi tahu backend bahwa ESP32 masih tersambung BLE dan HP daring.
  Future<void> heartbeat(String token, {bool off = false}) async {
    if (token.isEmpty || publishing || busy || _closed) return;
    if (!off && !connected) return;
    final client =
        MqttServerClient.withPort('mqtt.eu.thingsboard.cloud', 'hb-${_nonce()}', 8883)
          ..secure = true
          ..keepAlivePeriod = 20
          ..connectTimeoutPeriod = 6000
          ..setProtocolV311();
    try {
      final result = await client.connect(token).timeout(const Duration(seconds: 10));
      if (result?.state != MqttConnectionState.connected) return;
      final payload = MqttClientPayloadBuilder()
        ..addUTF8String(jsonEncode({'d1_link': off ? 'off' : 'ble'}));
      client.publishMessage('v1/devices/me/telemetry', MqttQos.atLeastOnce, payload.payload!);
      await Future<void>.delayed(const Duration(milliseconds: 600));
    } catch (_) {
      // Denyut berikutnya akan mencoba lagi.
    } finally {
      client.disconnect();
    }
  }

  Future<void> flush(String token) async {
    if (publishing || busy || _pending.isEmpty || _closed) return;
    if (token.isEmpty) {
      _update('Masukkan access token ThingsBoard perangkat');
      return;
    }
    publishing = true;
    _update('Menyambungkan broker MQTT melalui TLS');
    final client =
        MqttServerClient.withPort(
            'mqtt.eu.thingsboard.cloud',
            'gas-${_nonce()}',
            8883,
          )
          ..secure = true
          ..keepAlivePeriod = 20
          ..connectTimeoutPeriod = 6000
          ..setProtocolV311();
    try {
      final result = await client
          .connect(token)
          .timeout(const Duration(seconds: 15));
      if (result?.state != MqttConnectionState.connected) {
        throw StateError('Broker rejected');
      }
      broker = true;
      while (_pending.isNotEmpty && !_closed) {
        int? packetId;
        final published = client.published!
            .firstWhere(
              (message) =>
                  message.variableHeader?.messageIdentifier == packetId,
            )
            .timeout(const Duration(seconds: 10));
        final payload = MqttClientPayloadBuilder()
          ..addUTF8String(
            jsonEncode({
              'iot5_inference': _pending.first,
              'd1_source': 'iot5_ble_android',
            }),
          );
        packetId = client.publishMessage(
          'v1/devices/me/telemetry',
          MqttQos.atLeastOnce,
          payload.payload!,
        );
        await published;
        await _save(_pending.skip(1).toList(), sent + 1);
        _pending.removeAt(0);
        sent++;
        _update('PUBACK diterima · QoS 1');
        if (_pending.isNotEmpty) {
          await Future<void>.delayed(const Duration(seconds: 1));
        }
      }
    } catch (_) {
      _update(
        'Broker belum mengonfirmasi. Antrean disimpan untuk dicoba lagi.',
      );
    } finally {
      client.disconnect();
      broker = false;
      publishing = false;
      if (!_closed) notifyListeners();
    }
  }

  Future<void> _save(List<String> pending, int count) async {
    final file = _file!;
    final tmp = File('${file.path}.tmp');
    await tmp.writeAsString(
      jsonEncode({'sent': count, 'pending': pending}),
      flush: true,
    );
    await tmp.rename(file.path);
  }

  @override
  void dispose() {
    _closed = true;
    unawaited(_connection?.cancel());
    unawaited(_device?.disconnect());
    super.dispose();
  }
}

String _nonce() {
  final random = Random.secure();
  return List.generate(
    16,
    (_) => random.nextInt(256).toRadixString(16).padLeft(2, '0'),
  ).join();
}
