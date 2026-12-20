import { useEffect, useState } from 'react'
import { Cpu } from 'lucide-react'
import { api, getOperatorKey } from '../lib/api'
import { useApp } from '../lib/app'
import { SITE } from '../config/site'
import { ago, dateTime } from '../lib/format'
import { Badge, Empty, Panel, Progress } from '../components/ui'

const FOLD_METRICS = [
  { batch: 'day-1-morning', f1: 0.7133, balanced: 0.7500 },
  { batch: 'day-3-morning', f1: 0.6667, balanced: 0.7273 },
  { batch: 'day-2-morning', f1: 1.0000, balanced: 1.0000 },
  { batch: 'day-2-afternoon', f1: 0.8519, balanced: 0.8889 },
  { batch: 'day-4-afternoon', f1: 0.6667, balanced: 0.6667 },
]

function useIngestion() {
  const [data, setData] = useState(null)
  const [error, setError] = useState(null)
  useEffect(() => {
    if (!getOperatorKey()) { setError('locked'); return }
    let alive = true
    const load = () => api('/iot5/status', { operator: true })
      .then((d) => { if (alive) { setData(d); setError(null) } })
      .catch((e) => { if (alive) setError(e.message) })
    load()
    const t = setInterval(load, 10000)
    return () => { alive = false; clearInterval(t) }
  }, [])
  return { data, error }
}

export default function DashboardPage() {
  const { status, statusError, devices, model } = useApp()
  const ing = useIngestion()

  const relay = status?.d1_relay
  const deviceOnline = devices.filter((d) => d.online).length + (relay ? 1 : 0)
  const deviceTotal = devices.length + (relay && !devices.length ? 1 : 0)
  const dbOk = status?.database?.ok
  const tbOk = status?.thingsboard?.ok
  const backendOk = status?.backend?.ok

  return (
    <>
      <section className="bg-white text-ink">
        <div className="mx-auto max-w-7xl px-4 py-10 sm:px-6 lg:py-14">
          <p className="inline-block rounded-md bg-bench px-2.5 py-1 text-xs text-ink-soft">
            {SITE.department} · {SITE.campus}
          </p>
          <div className="mt-5 grid gap-8 lg:grid-cols-[1.4fr_1fr] lg:items-end">
            <div>
              <h1 className="font-display text-4xl font-semibold leading-tight sm:text-6xl">
                Sistem Inferensi<br />Sensor Gas D1
              </h1>
              <p className="mt-4 max-w-2xl text-base text-ink-soft sm:text-lg">
                Pantauan ESP32-S3, replay dataset UCI, inferensi TinyML, telemetri MQTT, dan pembaruan OTA.
              </p>
            </div>
            <div className="grid grid-cols-2 gap-3">
              <div className="rounded-2xl bg-bench p-4">
                <p className="text-xs text-ink-faint">Perangkat daring</p>
                <p className="num mt-1 text-3xl font-semibold">{deviceOnline}/{deviceTotal}</p>
              </div>
              <div className="rounded-2xl bg-bench p-4">
                <p className="text-xs text-ink-faint">Sumber D1</p>
                <p className="mt-1 font-display text-xl font-semibold">UCI 58 seri</p>
              </div>
            </div>
          </div>
        </div>
      </section>

      <div className="mx-auto max-w-7xl space-y-6 px-4 py-6 sm:px-6">
        {statusError && (
          <div className="rounded-lg border border-danger/30 bg-danger-light px-4 py-3 text-sm text-danger">
            Status platform tidak dapat diperbarui: {statusError}
          </div>
        )}

        <div className="grid grid-cols-2 gap-3 lg:grid-cols-4">
          <Panel className="p-4" title="Backend">
            <Badge tone={backendOk ? 'ok' : 'danger'} dot>{backendOk ? 'Daring' : 'Tidak tersedia'}</Badge>
            <p className="mt-2 text-xs text-ink-faint">{status?.backend?.latency_ms ? `${status.backend.latency_ms.toFixed(1)} ms` : 'Menunggu status'}</p>
          </Panel>
          <Panel className="p-4" title="Basis data">
            <Badge tone={dbOk ? 'ok' : 'danger'} dot>{dbOk ? 'Daring' : 'Tidak tersedia'}</Badge>
            <p className="mt-2 text-xs text-ink-faint">{status?.database?.kind || 'Belum terdeteksi'}</p>
          </Panel>
          <Panel className="p-4" title="ThingsBoard">
            <Badge tone={tbOk ? 'ok' : 'warn'} dot>{tbOk ? 'Terhubung' : 'Belum terhubung'}</Badge>
            <p className="mt-2 text-xs text-ink-faint">{status?.thingsboard?.latency_ms ? `${status.thingsboard.latency_ms.toFixed(1)} ms` : 'Konfigurasi belum aktif'}</p>
          </Panel>
          <Panel className="p-4" title="ESP32-S3">
            <Badge tone={deviceOnline ? 'live' : 'neutral'} dot>{relay ? 'Terhubung via Bluetooth' : deviceOnline ? `${deviceOnline} daring` : 'Belum ada'}</Badge>
            <p className="mt-2 text-xs text-ink-faint">{relay ? `Hasil terakhir ${ago(relay.seconds_since_seen)}` : devices.length ? `${devices.length} terdaftar` : 'Menunggu heartbeat atau relay HP'}</p>
          </Panel>
        </div>

        <div className="grid grid-cols-1 gap-6 xl:grid-cols-[1.45fr_1fr]">
          <Panel title="Model D1 — penilaian antar-batch" subtitle="D1 · klasifikasi 12 kelas · 5 lipatan GroupKFold">
            <div className="grid grid-cols-3 gap-3">
              <div className="rounded-xl bg-bench p-4">
                <p className="text-xs text-ink-soft">Macro-F1</p>
                <p className="num mt-1 text-2xl font-semibold">0.7797</p>
                <p className="text-xs text-ink-faint">SD lipatan 0.1447</p>
              </div>
              <div className="rounded-xl bg-bench p-4">
                <p className="text-xs text-ink-soft">Balanced accuracy</p>
                <p className="num mt-1 text-2xl font-semibold">0.8066</p>
                <p className="text-xs text-ink-faint">SD lipatan 0.1353</p>
              </div>
              <div className="rounded-xl bg-bench p-4">
                <p className="text-xs text-ink-soft">Bobot int8</p>
                <p className="num mt-1 text-2xl font-semibold">8.416</p>
                <p className="text-xs text-ink-faint">KB parameter numerik</p>
              </div>
            </div>
            <div className="mt-5 overflow-x-auto">
              <table className="table-base">
                <thead><tr><th>Batch uji</th><th>Macro-F1</th><th>Balanced accuracy</th></tr></thead>
                <tbody>
                  {FOLD_METRICS.map((r) => (
                    <tr key={r.batch}>
                      <td className="num">{r.batch}</td>
                      <td className="num">{r.f1.toFixed(4)}</td>
                      <td className="num">{r.balanced.toFixed(4)}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          </Panel>

          <Panel title="Kesehatan penerimaan" subtitle="Layanan IoT5 · penghitung per proses sejak backend menyala">
            {ing.data ? (
              <div className="space-y-3">
                {[['Diterima', ing.data.accepted], ['Ditolak (surat mati)', ing.data.rejected], ['Duplikat dibuang', ing.data.duplicates], ['Gagal simpan', ing.data.storage_errors], ['Baris tersimpan', ing.data.stored], ['Surat mati tersimpan', ing.data.dead_letters]].map(([k, v]) => (
                  <div key={k} className="flex items-center justify-between"><span className="text-sm text-ink-soft">{k}</span><b className="num">{v}</b></div>
                ))}
                <div className="flex flex-wrap gap-2 pt-1">
                  <Badge tone="warn" dot>Kontrak MQTT draf</Badge>
                  <Badge tone="neutral" dot>Uji end-to-end terbuka</Badge>
                </div>
              </div>
            ) : (
              <div className="space-y-3">
                <p className="text-sm text-ink-soft">
                  {ing.error === 'locked' ? 'Masukkan kunci operator untuk melihat penghitung penerimaan.' : ing.error ? `Penghitung tidak dapat dimuat: ${ing.error}` : 'Memuat penghitung…'}
                </p>
                <div className="flex flex-wrap gap-2">
                  <Badge tone="warn" dot>Kontrak MQTT draf</Badge>
                  <Badge tone="neutral" dot>Uji end-to-end terbuka</Badge>
                </div>
              </div>
            )}
          </Panel>
        </div>

        <div className="grid grid-cols-1 gap-6 lg:grid-cols-3">
          <Panel title="Alur komunikasi" subtitle="Rantai data ujung ke ujung">
            <div className="space-y-3">
              {['ESP32-S3', 'MQTT / ThingsBoard', 'Backend Railway', 'Dashboard'].map((s, i) => (
                <div key={s} className="flex items-center gap-3">
                  <div className={`flex h-8 w-8 items-center justify-center rounded-full text-xs font-semibold ${i === 0 ? 'bg-roast text-white' : 'bg-bench text-ink-soft'}`}>{i + 1}</div>
                  <div className="min-w-0 flex-1"><p className="text-sm font-medium">{s}</p>{i < 3 && <div className="mt-2 h-px bg-line" />}</div>
                </div>
              ))}
            </div>
          </Panel>

          <Panel title="Replay D1" subtitle="Keluaran ESP32/host">
            <div className="space-y-3">
              <div className="flex items-center justify-between"><span className="text-sm text-ink-soft">Vektor host diuji</span><b className="num">100</b></div>
              <div className="flex items-center justify-between"><span className="text-sm text-ink-soft">Beda label</span><b className="num">0</b></div>
              <div className="flex items-center justify-between"><span className="text-sm text-ink-soft">Selisih skor maks.</span><b className="num">~1.20×10⁻⁷</b></div>
              {status?.d1_relay?.latest && (
                <div className="rounded-lg border border-line bg-bench p-3 text-sm">
                  <p className="text-xs text-ink-soft">Hasil terakhir dari HP → ESP32 → MQTT</p>
                  <p className="mt-1 font-medium">{status.d1_relay.latest.sample_id || '—'} · {status.d1_relay.latest.label || '—'}</p>
                  <p className="num text-xs text-ink-faint">{status.d1_relay.latest.inference_us ?? '—'} µs</p>
                </div>
              )}
              <Progress value={1} tone="bean" label="Paritas replay host" />
              <a href="#/replay" className="btn-ghost mt-2 w-full">Buka detail replay</a>
            </div>
          </Panel>

          <Panel title="Waktu inferensi" subtitle="ESP32-S3 · 160 MHz · 1000 ulangan">
            <div className="grid grid-cols-3 gap-2 text-center">
              <div><p className="num text-xl font-semibold">866</p><p className="text-xs text-ink-soft">median µs</p></div>
              <div><p className="num text-xl font-semibold">884</p><p className="text-xs text-ink-soft">p95 µs</p></div>
              <div><p className="num text-xl font-semibold">897</p><p className="text-xs text-ink-soft">maks. µs</p></div>
            </div>
            <p className="mt-4 text-xs text-ink-faint">Timer di sekitar fungsi inferensi. Belum termasuk serial atau jaringan.</p>
          </Panel>
        </div>

        <Panel title="Perangkat terdaftar" subtitle="Versi firmware dan status koneksi">
          {devices.length ? (
            <div className="grid gap-3 md:grid-cols-2">
              {devices.map((d) => (
                <article key={d.device_id} className="flex items-center gap-3 rounded-xl border border-line p-4">
                  <Cpu className="h-6 w-6 shrink-0 text-ink-soft" />
                  <div className="min-w-0 flex-1">
                    <p className="font-medium">{d.device_id}</p>
                    <p className="text-xs text-ink-soft">fw {d.fw_version || '—'} · {ago(d.seconds_since_seen)}</p>
                  </div>
                  <Badge tone={d.online ? 'live' : 'danger'} dot>{d.online ? 'Daring' : 'Luring'}</Badge>
                </article>
              ))}
            </div>
          ) : (
            <Empty icon={Cpu} title="Belum ada perangkat">Perangkat akan muncul setelah mengirim heartbeat pertama.</Empty>
          )}
        </Panel>

        <div className="flex flex-wrap items-center justify-between gap-3 text-xs text-ink-faint">
          <span>Model: {model?.name || model?.model_name || 'Model D1'}</span>
          {status?.backend?.server_time && <span>Server: {dateTime(status.backend.server_time)}</span>}
        </div>
      </div>
    </>
  )
}
