import 'dart:async';

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';

import 'gateway.dart';

const ink = Color(0xff171717);
const paper = Color(0xfff5f3ef);
const line = Color(0xffdedad3);
const orange = Color(0xffbf3500);
const muted = Color(0xff625e57);

void main() => runApp(const GasApp());

class GasApp extends StatelessWidget {
  const GasApp({super.key});

  @override
  Widget build(BuildContext context) {
    final colors = ColorScheme.fromSeed(seedColor: orange)
        .copyWith(primary: orange, surface: Colors.white, onSurface: ink);
    return MaterialApp(
      title: 'Monitoring Gas',
      debugShowCheckedModeBanner: false,
      theme: ThemeData(
        colorScheme: colors,
        scaffoldBackgroundColor: paper,
        useMaterial3: true,
        inputDecorationTheme: const InputDecorationTheme(
          border: OutlineInputBorder(),
          isDense: true,
        ),
      ),
      home: const GasScreen(),
    );
  }
}

class GasScreen extends StatefulWidget {
  const GasScreen({super.key});

  @override
  State<GasScreen> createState() => _GasScreenState();
}

class _GasScreenState extends State<GasScreen> {
  final gateway = GasGateway();
  final token = TextEditingController();
  final physical = TextEditingController();
  final samples = <String, List<double>>{};
  String? selected;
  List<double> features = [];
  bool live = false;
  Timer? _beat;
  bool synthetic = false;
  String? inputError;

  @override
  void initState() {
    super.initState();
    unawaited(load());
    _beat = Timer.periodic(const Duration(seconds: 25), (_) => unawaited(gateway.heartbeat(token.text.trim())));
  }

  Future<void> load() async {
    try {
      await gateway.load();
      final source = await rootBundle.loadString('assets/uci_d1.txt');
      if (!mounted) return;
      for (final row in source.trim().split('\n')) {
        final parts = row.trim().split('|');
        samples[parts[0]] = parts[1].split(',').map(double.parse).toList();
      }
      select(samples.keys.first);
    } catch (_) {
      if (mounted) {
        setState(
          () => inputError = 'Cuplikan atau antrean lokal tidak dapat dimuat',
        );
      }
    }
  }

  void select(String id) => setState(() {
    selected = id;
    features = [...samples[id]!];
    synthetic = false;
    inputError = null;
  });

  Future<void> send() async {
    setState(() => inputError = null);
    List<double>? values;
    if (live) {
      final parsed = physical.text
          .trim()
          .split(RegExp(r'[,;\s]+'))
          .map(double.tryParse)
          .toList();
      if (parsed.length != 416 || parsed.any((v) => v == null || !v.isFinite)) {
        setState(
          () => inputError = 'Masukkan 416 fitur D1 numerik dan hingga, berurutan sesuai skema',
        );
        return;
      }
      values = parsed.cast<double>();
    } else if (selected == null) {
      return;
    } else if (synthetic) {
      values = features;
    }
    await gateway.infer(
      live: live,
      synthetic: synthetic,
      sample: live ? null : selected,
      values: values,
      token: token.text.trim(),
    );
  }

  @override
  void dispose() {
    _beat?.cancel();
    token.dispose();
    physical.dispose();
    gateway.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => Scaffold(
    body: SafeArea(
      child: ListenableBuilder(
        listenable: gateway,
        builder: (context, _) {
          final result = gateway.latest;
          final blocked = gateway.busy || gateway.publishing;
          return Center(
            child: ConstrainedBox(
              constraints: const BoxConstraints(maxWidth: 570),
              child: ListView(
                padding: const EdgeInsets.fromLTRB(18, 20, 18, 30),
                children: [
                  const Text(
                    'MONITORING GAS',
                    style: TextStyle(
                      fontSize: 33,
                      fontWeight: FontWeight.w900,
                      letterSpacing: -1.8,
                      height: 1,
                    ),
                  ),
                  const SizedBox(height: 5),
                  const Text(
                    'Gateway BLE → MQTT',
                    style: TextStyle(color: muted),
                  ),
                  const SizedBox(height: 17),
                  block(
                    Row(
                      children: [
                        Icon(
                          Icons.bluetooth,
                          color: gateway.connected ? orange : muted,
                          size: 20,
                        ),
                        const SizedBox(width: 9),
                        Expanded(
                          child: Text(
                            gateway.connected
                                ? 'ESP32-S3 terhubung'
                                : 'ESP32-S3 belum terhubung',
                            style: const TextStyle(fontWeight: FontWeight.w700),
                          ),
                        ),
                        OutlinedButton(
                          onPressed: blocked || gateway.connected
                              ? null
                              : gateway.connect,
                          child: const Text('Cari ESP32'),
                        ),
                      ],
                    ),
                  ),
                  const SizedBox(height: 16),
                  SegmentedButton<bool>(
                    segments: const [
                      ButtonSegment(
                        value: false,
                        label: Text('Dummy / Replay'),
                      ),
                      ButtonSegment(value: true, label: Text('Sensor fisik')),
                    ],
                    selected: {live},
                    onSelectionChanged: blocked
                        ? null
                        : (selection) => setState(() {
                            live = selection.first;
                            synthetic = false;
                            if (selected != null) {
                              features = [...samples[selected]!];
                            }
                            inputError = null;
                          }),
                  ),
                  const SizedBox(height: 12),
                  block(
                    Column(
                      crossAxisAlignment: CrossAxisAlignment.stretch,
                      children: [
                        heading(
                          live ? 'SENSOR FISIK · LIVE' : 'CUPLIKAN UCI D1',
                        ),
                        const SizedBox(height: 12),
                        if (live) ...[
                          TextField(
                            controller: physical,
                            enabled: !blocked,
                            minLines: 3,
                            maxLines: 5,
                            decoration: const InputDecoration(
                              labelText: '416 fitur dari akuisisi sensor',
                              hintText:
                                  'Tempel vektor fitur yang sudah diekstrak',
                            ),
                          ),
                          const SizedBox(height: 8),
                          const Text(
                            'Mode live menguji alur sensor. Tanpa label acuan, hasilnya tidak mengukur akurasi.',
                            style: TextStyle(color: muted),
                          ),
                        ] else ...[
                          DropdownButtonFormField<String>(
                            initialValue: selected,
                            isExpanded: true,
                            decoration: const InputDecoration(
                              labelText: 'Sampel replay',
                            ),
                            items: samples.keys
                                .map(
                                  (id) => DropdownMenuItem(
                                    value: id,
                                    child: Text(
                                      '${{'uci-100': 'Udara', 'uci-101': 'Etanol', 'uci-108': 'Aseton'}[id]!} · $id',
                                    ),
                                  ),
                                )
                                .toList(),
                            onChanged: blocked
                                ? null
                                : (id) {
                                    if (id != null) select(id);
                                  },
                          ),
                          const SizedBox(height: 9),
                          for (var i = 0; i < 4 && i < features.length; i++)
                            featureSlider(i, blocked),
                        ],
                        SwitchListTile(
                          contentPadding: EdgeInsets.zero,
                          title: const Text('Tandai sebagai data sintetis'),
                          value: synthetic,
                          onChanged: blocked
                              ? null
                              : (on) => setState(() {
                                  synthetic = on;
                                  if (!on && !live && selected != null) {
                                    features = [...samples[selected]!];
                                  }
                                }),
                        ),
                        if (inputError != null)
                          Text(
                            inputError!,
                            style: const TextStyle(color: orange),
                          ),
                        FilledButton.icon(
                          onPressed: gateway.connected && !blocked
                              ? send
                              : null,
                          icon: const Icon(Icons.arrow_forward, size: 18),
                          label: Text(
                            blocked ? 'Memproses' : 'Kirim data ke ESP32',
                          ),
                        ),
                      ],
                    ),
                  ),
                  const SizedBox(height: 12),
                  block(
                    Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        heading('HASIL INFERENSI ESP32-S3'),
                        const SizedBox(height: 9),
                        if (result == null)
                          const Text(
                            'Menunggu hasil dari perangkat',
                            style: TextStyle(color: muted),
                          )
                        else ...[
                          Wrap(
                            spacing: 13,
                            runSpacing: 3,
                            crossAxisAlignment: WrapCrossAlignment.center,
                            children: [
                              Text(
                                result['label'].toString().toUpperCase(),
                                style: const TextStyle(
                                  fontSize: 30,
                                  fontWeight: FontWeight.w900,
                                  height: 1.1,
                                ),
                              ),
                              Text(
                                score(result),
                                style: const TextStyle(
                                  fontSize: 27,
                                  fontWeight: FontWeight.w800,
                                  color: orange,
                                ),
                              ),
                            ],
                          ),
                          const SizedBox(height: 9),
                          Text(
                            [
                              result['mode'],
                              (result['synthetic'] == true
                                  ? 'sintetis'
                                  : 'nonsintetis'),
                              '${result['latensi_inferensi_us']} µs',
                            ].join(' · '),
                          ),
                          Text(
                            result['model_id'].toString(),
                            style: const TextStyle(color: muted),
                          ),
                        ],
                      ],
                    ),
                  ),
                  const SizedBox(height: 12),
                  block(
                    Column(
                      crossAxisAlignment: CrossAxisAlignment.stretch,
                      children: [
                        const Text(
                          'STATUS GATEWAY BLE → MQTT',
                          style: TextStyle(
                            fontWeight: FontWeight.w800,
                            color: Color(0xffff975c),
                          ),
                        ),
                        const SizedBox(height: 10),
                        Row(
                          children: [
                            metric('Terkirim', gateway.sent.toString()),
                            metric(
                              'Antrean offline',
                              gateway.queued.toString(),
                            ),
                            metric('QoS', '1'),
                          ],
                        ),
                        const Divider(color: Color(0xff444444), height: 23),
                        Text(
                          gateway.log,
                          style: const TextStyle(color: Colors.white),
                        ),
                        Text(
                          gateway.broker
                              ? 'Broker sedang terhubung'
                              : 'Broker dibuka saat pengiriman',
                          style: const TextStyle(color: Color(0xffc9c5c1)),
                        ),
                      ],
                    ),
                    dark: true,
                  ),
                  const SizedBox(height: 12),
                  block(
                    Column(
                      crossAxisAlignment: CrossAxisAlignment.stretch,
                      children: [
                        TextField(
                          controller: token,
                          obscureText: true,
                          autocorrect: false,
                          enableSuggestions: false,
                          decoration: const InputDecoration(
                            labelText: 'Access token ThingsBoard EU',
                          ),
                        ),
                        const SizedBox(height: 8),
                        OutlinedButton(
                          onPressed: !blocked && gateway.queued > 0
                              ? () => gateway.flush(token.text.trim())
                              : null,
                          child: const Text('Kirim antrean MQTT'),
                        ),
                      ],
                    ),
                  ),
                ],
              ),
            ),
          );
        },
      ),
    ),
  );

  Widget featureSlider(int i, bool blocked) {
    final baseline = samples[selected]![i];
    final span = baseline.abs() * 2 + .025;
    return Row(
      children: [
        SizedBox(
          width: 79,
          child: Text('S1 R${i + 1} Alf', style: const TextStyle(fontSize: 12)),
        ),
        Expanded(
          child: Slider(
            min: baseline - span,
            max: baseline + span,
            value: features[i],
            onChanged: blocked
                ? null
                : (value) => setState(() {
                    features[i] = value;
                    synthetic = true;
                  }),
          ),
        ),
        SizedBox(
          width: 60,
          child: Text(
            features[i].toStringAsFixed(4),
            textAlign: TextAlign.right,
          ),
        ),
      ],
    );
  }
}

String score(Map<String, dynamic> r) {
  final scores = r['skor'] as List;
  final index = r['label_idx'] as int;
  return index >= 0 && index < scores.length && scores[index] is num
      ? '${((scores[index] as num) * 100).toStringAsFixed(1)}%'
      : '—';
}

Widget heading(String text) => Text(
  text,
  style: const TextStyle(fontSize: 13, fontWeight: FontWeight.w800),
);
Widget metric(String name, String value) => Expanded(
  child: Column(
    crossAxisAlignment: CrossAxisAlignment.start,
    children: [
      Text(
        name,
        style: const TextStyle(fontSize: 11, color: Color(0xffc9c5c1)),
      ),
      Text(
        value,
        style: const TextStyle(
          color: Colors.white,
          fontWeight: FontWeight.w900,
          fontSize: 21,
        ),
      ),
    ],
  ),
);

Widget block(Widget child, {bool dark = false}) => Material(
  color: dark ? ink : Colors.white,
  shape: RoundedRectangleBorder(
    borderRadius: BorderRadius.circular(13),
    side: BorderSide(color: dark ? ink : line),
  ),
  child: Padding(padding: const EdgeInsets.all(15), child: child),
);
