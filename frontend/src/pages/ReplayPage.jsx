import { Cpu, FileCheck2, Radio, ShieldAlert } from 'lucide-react'
import { PageHeader } from '../components/Chrome'
import { Badge, Panel } from '../components/ui'
import { useApp } from '../lib/app'

const ROWS = [
  ['day-1-morning', 19, 0.7133, 0.7500],
  ['day-3-morning', 11, 0.6667, 0.7273],
  ['day-2-morning', 10, 1.0000, 1.0000],
  ['day-2-afternoon', 10, 0.8519, 0.8889],
  ['day-4-afternoon', 8, 0.6667, 0.6667],
]

export default function ReplayPage() {
  const { devices, deviceId, status } = useApp()
  const dev = devices.find((d) => d.device_id === deviceId)

  return (
    <>
      <PageHeader title="Replay D1" subtitle="D1 — Gas Sensor Array Under Flow Modulation">
        Pemutaran cuplikan UCI melalui jalur inferensi ESP32 untuk memverifikasi model dan telemetri.
      </PageHeader>
      <div className="mx-auto max-w-7xl space-y-6 px-4 py-6 sm:px-6">
        <div className="grid grid-cols-1 gap-6 lg:grid-cols-3">
          <Panel title="Sumber data">
            <div className="space-y-2 text-sm">
              <p><b>Dataset:</b> D1 / UCI</p>
              <p><b>Seri waktu:</b> 58</p>
              <p><b>Kelas:</b> 12</p>
              <p><b>Mode:</b> <Badge tone="live" dot>replay</Badge></p>
            </div>
          </Panel>
          <Panel title="Paritas komputasi">
            <div className="grid grid-cols-2 gap-3 text-center">
              <div className="rounded-lg bg-bench p-3"><p className="num text-2xl font-semibold">100</p><p className="text-xs text-ink-soft">vektor diuji</p></div>
              <div className="rounded-lg bg-bench p-3"><p className="num text-2xl font-semibold">0</p><p className="text-xs text-ink-soft">beda label</p></div>
            </div>
            <p className="mt-3 text-xs text-ink-faint">Selisih skor maksimum: sekitar 1.20×10⁻⁷.</p>
          </Panel>
          <Panel title="Perangkat">
            {dev ? (
              <div className="space-y-2 text-sm">
                <p><b>ID:</b> {dev.device_id}</p>
                <p><b>Firmware:</b> {dev.fw_version || '—'}</p>
                <Badge tone={dev.online ? 'live' : 'danger'} dot>{dev.online ? 'Daring' : 'Luring'}</Badge>
              </div>
            ) : (
              <p className="text-sm text-ink-soft">Belum ada perangkat terpilih.</p>
            )}
            {status?.d1_relay?.latest && (
              <div className="mt-3 rounded-lg border border-line bg-bench p-3 text-sm">
                <p className="text-xs text-ink-soft">Hasil relay terakhir</p>
                <p className="mt-1 font-medium">{status.d1_relay.latest.sample_id} · {status.d1_relay.latest.label}</p>
                <p className="num text-xs text-ink-faint">{status.d1_relay.latest.inference_us} µs</p>
              </div>
            )}
          </Panel>
        </div>

        <Panel title="Validasi lintas batch" subtitle="Skor model int8 pada lipatan uji luar">
          <div className="overflow-x-auto">
            <table className="table-base">
              <thead><tr><th>Batch uji</th><th>Jumlah uji</th><th>Macro-F1</th><th>Balanced accuracy</th></tr></thead>
              <tbody>
                {ROWS.map(([batch, count, f1, balanced]) => (
                  <tr key={batch}>
                    <td className="num">{batch}</td><td className="num">{count}</td><td className="num">{f1.toFixed(4)}</td><td className="num">{balanced.toFixed(4)}</td>
                  </tr>
                ))}
              </tbody>
              <tfoot><tr><td className="font-medium">Rata-rata</td><td>58</td><td className="num font-medium">0.7797</td><td className="num font-medium">0.8066</td></tr></tfoot>
            </table>
          </div>
        </Panel>

        <div className="grid grid-cols-1 gap-6 lg:grid-cols-2">
          <Panel title="Waktu inferensi ESP32-S3" subtitle="160 MHz · 1000 pengulangan · cache warm">
            <div className="grid grid-cols-3 gap-3 text-center">
              <div className="rounded-lg bg-bench p-4"><p className="num text-2xl font-semibold">866 µs</p><p className="text-xs text-ink-soft">Median</p></div>
              <div className="rounded-lg bg-bench p-4"><p className="num text-2xl font-semibold">884 µs</p><p className="text-xs text-ink-soft">P95</p></div>
              <div className="rounded-lg bg-bench p-4"><p className="num text-2xl font-semibold">897 µs</p><p className="text-xs text-ink-soft">Maksimum</p></div>
            </div>
          </Panel>
          <Panel title="Batas klaim" subtitle="Replay tidak sama dengan pengujian sensor live">
            <div className="flex gap-3">
              <ShieldAlert className="h-6 w-6 shrink-0 text-warn" />
              <p className="text-sm text-ink-soft">
                Replay membuktikan kesetaraan komputasi dan jalur telemetri terhadap data berlabel UCI.
                Angka replay tidak boleh dilaporkan sebagai akurasi pengenalan gas pada larik sensor fisik.
              </p>
            </div>
          </Panel>
        </div>

        <Panel title="Bukti yang tersedia" subtitle="Artefak hasil repositori">
          <div className="grid gap-3 text-sm md:grid-cols-2">
            <div className="flex gap-3 rounded-lg border border-line p-3"><FileCheck2 className="h-5 w-5 text-bean" /><span>Manifes uji dan lima lipatan tersimpan.</span></div>
            <div className="flex gap-3 rounded-lg border border-line p-3"><Cpu className="h-5 w-5 text-bean" /><span>Bobot int8 diekspor otomatis ke firmware Rust.</span></div>
            <div className="flex gap-3 rounded-lg border border-line p-3"><Radio className="h-5 w-5 text-bean" /><span>Hasil replay papan tersedia pada log serial.</span></div>
            <div className="flex gap-3 rounded-lg border border-line p-3"><ShieldAlert className="h-5 w-5 text-warn" /><span>Pengujian live dan MQTT seluruh topik masih terbuka.</span></div>
          </div>
        </Panel>
      </div>
    </>
  )
}
