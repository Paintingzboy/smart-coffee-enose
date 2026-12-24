import { Github } from 'lucide-react'
import { PageHeader } from '../components/Chrome'
import { Panel } from '../components/ui'
import { SITE } from '../config/site'

export default function AboutPage() {
  return (
    <>
      <PageHeader title="Tentang sistem">
        Sistem IoT terintegrasi untuk inferensi sensor gas D1, telemetri MQTT, penyimpanan cloud, dan OTA.
      </PageHeader>
      <div className="mx-auto max-w-7xl space-y-6 px-4 py-6 sm:px-6">
        <Panel title="Arsitektur ujung ke ujung" subtitle="Aliran telemetri utama">
          <div className="grid gap-3 md:grid-cols-5">
            {[
              ['1', 'Dataset UCI D1', '58 seri · 12 kelas'],
              ['2', 'Pelatihan Python', 'GroupKFold · int8'],
              ['3', 'ESP32-S3', 'Rust · inferensi'],
              ['4', 'MQTT / ThingsBoard', 'telemetri & status'],
              ['5', 'Railway', 'API · dashboard · data'],
            ].map(([n, title, sub]) => (
              <div key={n} className="rounded-xl border border-line p-4">
                <div className="flex h-8 w-8 items-center justify-center rounded-full bg-roast text-xs font-semibold text-white">{n}</div>
                <p className="mt-3 font-medium">{title}</p>
                <p className="mt-1 text-xs text-ink-soft">{sub}</p>
              </div>
            ))}
          </div>
        </Panel>

        <div className="grid gap-6 lg:grid-cols-2">
          <Panel title="Lingkup implementasi">
            <ul className="space-y-2 text-sm text-ink-soft">
              <li>· Pembacaan dan pembagian data D1 menurut batch.</li>
              <li>· Pelatihan Python dan ekspor bobot int8 ke Rust.</li>
              <li>· Inferensi replay pada ESP32-S3.</li>
              <li>· Penerimaan dan penyimpanan telemetri.</li>
              <li>· OTA dan pemantauan perangkat.</li>
            </ul>
          </Panel>
          <Panel title="Batas klaim">
            <ul className="space-y-2 text-sm text-ink-soft">
              <li>· Mode replay hanya membuktikan inferensi pada cuplikan UCI.</li>
              <li>· Belum menyatakan akurasi pada larik sensor fisik baru.</li>
              <li>· Mode live membutuhkan dataset/label acuan independen.</li>
              <li>· Kontrak MQTT dan OTA lintas kelas masih perlu dibekukan.</li>
            </ul>
          </Panel>
        </div>

        <Panel title="Informasi akademis">
          <dl className="grid gap-4 text-sm sm:grid-cols-3">
            <div><dt className="text-ink-soft">Mata kuliah</dt><dd className="mt-1 font-medium">{SITE.course}</dd></div>
            <div><dt className="text-ink-soft">Kelas</dt><dd className="mt-1 font-medium">{SITE.classLabel}</dd></div>
            <div><dt className="text-ink-soft">Dosen pengampu</dt><dd className="mt-1 font-medium">{SITE.lecturer}</dd></div>
          </dl>
          <a href={SITE.repoUrl} target="_blank" rel="noreferrer" className="btn-ghost mt-5">
            <Github className="h-4 w-4" /> Repository GitHub
          </a>
        </Panel>
      </div>
    </>
  )
}
