import { useEffect, useState } from 'react'
import { createPortal, flushSync } from 'react-dom'
import { Activity, AlertCircle, ArrowUpRight, Bluetooth, Cloud, Cpu, Database, Printer, Server } from 'lucide-react'
import { CartesianGrid, Line, LineChart, ResponsiveContainer, Tooltip, XAxis, YAxis } from 'recharts'
import { useApp } from '../lib/app'
import { api } from '../lib/api'
import { usePolling } from '../lib/hooks'

const date = (value) => value ? new Date(value).toLocaleString('id-ID', { timeZone: 'UTC' }) : '—'
const percent = (value) => Number.isFinite(value) ? (value * 100).toLocaleString('id-ID', { maximumFractionDigits: 1 }) + '%' : '—'
const count = (value) => Number.isFinite(value) ? value.toLocaleString('id-ID') : '—'
const names = { air: 'Udara', ace: 'Aseton', eth: 'Etanol' }
const gas = (value) => value?.split('-').map((part) => names[part] || part).join(' ') || '—'
const confidence = (message) => message?.skor?.[message.label_idx]

function PrintAnalysis({ row }) {
  const [snapshot, setSnapshot] = useState(null)
  const print = () => {
    window.addEventListener('afterprint', () => setSnapshot(null), { once: true })
    flushSync(() => setSnapshot(row))
    window.print()
  }
  const result = snapshot?.payload
  return <>
    <button className="gas-button gas-secondary gas-print-button" type="button" onClick={print}>
      <Printer size={15} /> Cetak hasil
    </button>
    {result && createPortal(<article className="gas-print-sheet">
      <p>MONITORING GAS · ESP32-S3 / UCI D1</p>
      <h1>Hasil Analisis ML</h1>
      <h2>{gas(result.label)} · {percent(confidence(result))}</h2>
      <dl>
        {[
          ['Prediksi model', result.label],
          ['Perangkat', result.device_id],
          ['Sampel', result.sumber_cuplikan],
          ['Waktu hasil (UTC)', date(snapshot.effective_at)],
          ['Sumber waktu', result.ts_sync ? 'Jam perangkat' : 'Waktu terima server'],
          ['Mode', result.mode],
          ['Data sintetis', result.synthetic ? 'Ya' : 'Tidak'],
          ['Model ID', result.model_id],
          ['Firmware', result.fw_version],
          ['Latensi inferensi', count(result.latensi_inferensi_us) + ' µs'],
          ['ID pesan', result.msg_id],
          ['SHA-256 bobot', result.model_sha256],
        ].map(([label, value]) => <div key={label}><dt>{label}</dt><dd>{value ?? '—'}</dd></div>)}
      </dl>
      <p>{result.mode === 'replay' ? 'Hasil ini berasal dari replay satu sampel D1.' : 'Hasil ini berasal dari pembacaan sensor live.'} Persentase menunjukkan keyakinan model untuk sampel ini. Akurasi model dihitung terpisah dari kumpulan data uji.</p>
    </article>, document.body)}
  </>
}

function Status({ icon: Icon, name, value, detail, active }) {
  return <article className="gas-card gas-stat">
    <div className="gas-stat-label"><Icon size={16} />{name}</div>
    <strong><span className={active ? 'gas-dot gas-dot-active' : 'gas-dot'} />{value}</strong>
    <small>{detail}</small>
  </article>
}

function Result({ row, relay }) {
  const result = row?.payload
  return <article className="gas-card gas-result">
    <div className="gas-card-head">
      <h2>Hasil inferensi dari ESP32-S3</h2>
      {result && <PrintAnalysis row={row} />}
    </div>
    {result || relay?.label ? <>
      <div className="gas-result-display"><strong>{gas(result?.label || relay?.label)}</strong><b>{percent(confidence(result))}</b></div>
      <div className="gas-chips">
        <span>{result?.mode || 'replay'}</span>
        {result && <span>Synthetic: {String(result.synthetic)}</span>}
        {result && <span>{result.ts_sync ? 'Waktu sinkron' : 'Waktu terima server'}</span>}
      </div>
      <dl className="gas-data">
        <div><dt>Model ID</dt><dd>{result?.model_id || '—'}</dd></div>
        <div><dt>Firmware</dt><dd>{result?.fw_version || '—'}</dd></div>
        <div><dt>Latensi inferensi</dt><dd>{count(result?.latensi_inferensi_us ?? relay?.inference_us)} µs</dd></div>
        <div><dt>Sumber</dt><dd>{result?.sumber_cuplikan || relay?.sample_id || result?.device_id || '—'}</dd></div>
        <div className="gas-full"><dt>SHA-256 bobot</dt><dd className="gas-mono">{result?.model_sha256 || '—'}</dd></div>
      </dl>
      <p className="gas-muted">{result?.mode === 'live' ? 'Uji data live tanpa label acuan tidak mengukur akurasi.' : 'Replay D1 memakai fitur dari rekaman UCI. Skor adalah keyakinan prediksi model.'}</p>
    </> : <div className="gas-empty"><Cpu size={23} /><strong>Menunggu hasil D1</strong><p>Hubungkan ESP32 dan kirim sampel dari Serial Monitor atau aplikasi gateway.</p></div>}
  </article>
}

function Trend({ rows, range, setRange }) {
  const points = [...rows].reverse().flatMap((row) => {
    const score = confidence(row.payload)
    return Number.isFinite(score) ? [{ at: row.effective_at, score: score * 100, label: row.payload.label }] : []
  })
  return <article className="gas-card gas-trend">
    <div className="gas-card-head"><h2>Tren keyakinan model</h2><select aria-label="Rentang tren" value={range} onChange={(e) => setRange(e.target.value)}><option value="1">1 jam</option><option value="24">24 jam</option><option value="168">7 hari</option></select></div>
    {points.length ? <div className="gas-chart"><ResponsiveContainer width="100%" height="100%">
      <LineChart data={points} margin={{ top: 12, right: 10, bottom: 8, left: -20 }}>
        <CartesianGrid vertical={false} stroke="#e7e4df" /><XAxis dataKey="at" tickFormatter={(at) => at.slice(11, 16)} minTickGap={24} />
        <YAxis domain={[0, 100]} unit="%" /><Tooltip labelFormatter={date} formatter={(value, _key, item) => [value.toFixed(1) + '%', gas(item.payload.label)]} />
        <Line type="linear" dataKey="score" stroke="#e94c10" strokeWidth={2.3} dot={{ r: 3 }} isAnimationActive={false} />
      </LineChart>
    </ResponsiveContainer></div> : <div className="gas-empty gas-chart-empty"><Activity size={23} /><strong>Belum ada data pada periode ini</strong></div>}
    <p className="gas-muted">Keyakinan klasifikasi dalam persen per waktu UTC.</p>
  </article>
}

export function GasMonitoring() {
  const { status, statusError } = useApp()
  const [range, setRange] = useState('24')
  const [deviceId, setDeviceId] = useState('')
  const [from, setFrom] = useState(() => new Date(Date.now() - 24 * 3600000).toISOString())
  const updateRange = (hours) => { setRange(hours); setFrom(new Date(Date.now() - Number(hours) * 3600000).toISOString()) }
  const query = new URLSearchParams({ from })
  if (deviceId) query.set('device', deviceId)
  const { data, error } = usePolling('/iot5/monitor?' + query, 5000)
  const rows = data?.inference || []
  const devices = status?.devices || []
  const active = devices.find((device) => device.online)
  const relay = status?.d1_relay
  const db = status?.database
  const ing = data?.ingestion
  const ids = [...new Set([...devices.map((d) => d.device_id), ...rows.map((r) => r.payload.device_id), ...(deviceId ? [deviceId] : [])])].sort()
  const adc = data?.raw?.payload
  const channels = adc?.nilai_adc || active?.live?.v || []
  const registered = new Map(devices.map((d) => [d.device_id, d]))
  for (const row of [...(data?.states || [])].reverse()) {
    const state = row.payload
    const existing = registered.get(state.device_id)
    const explicitOffline = state.status === 'offline'
    registered.set(state.device_id, { ...existing, device_id: state.device_id,
      fw_version: existing?.fw_version || state.fw_version,
      online: explicitOffline ? false : existing?.online ?? (Date.now() - Date.parse(row.received_at) < 60000),
      state: explicitOffline && state.alasan === 'shutdown' ? 'shutdown' : existing?.state })
  }
  return <>
    <div className="gas-heading">
      <div><h1>Monitoring</h1><p>Inferensi gas · telemetri ESP32-S3</p></div>
      <label className="gas-inline-filter">Perangkat <select value={deviceId} onChange={(e) => setDeviceId(e.target.value)}><option value="">Semua perangkat</option>{ids.map((id) => <option key={id}>{id}</option>)}</select></label>
    </div>
    {(statusError || error) && <p className="gas-error" role="alert">{statusError || error}</p>}
    <div className="gas-grid-status">
      <Status icon={relay && !active ? Bluetooth : Cpu} name="ESP32-S3" active={!!active || !!relay} value={active ? 'Daring' : relay ? 'Terhubung' : 'Menunggu'} detail={active ? active.device_id + ' · ' + (active.fw_version || 'versi belum ada') : relay ? 'ESP32-S3 online · internet aktif' : 'Menunggu sinyal perangkat'} />
      <Status icon={Database} name="Database Azure SQL" active={db?.ok && db?.kind === 'azure-sql'} value={db?.ok ? db.kind === 'azure-sql' ? 'Terhubung' : 'Memori lokal' : 'Belum terhubung'} detail={db?.kind === 'azure-sql' ? 'Azure SQL · ' + Number(db.latency_ms || 0).toFixed(1) + ' ms' : db?.kind === 'memory' ? 'Penyimpanan pengembangan' : 'Menunggu konfigurasi'} />
      <Status icon={Cloud} name="ThingsBoard" active={status?.thingsboard?.ok} value={status?.thingsboard?.ok ? 'Terhubung' : 'Belum terhubung'} detail={status?.thingsboard?.url?.replace(/^https:\/\//, '') || 'Broker telemetri'} />
      <Status icon={Server} name="Server backend" active={!!status?.backend && !statusError} value={status?.backend && !statusError ? 'Aktif' : 'Memeriksa'} detail={status?.backend ? 'Rust / Axum · ' + status.backend.version : 'API status'} />
    </div>
    <div className="gas-grid-two"><Result row={rows[0]} relay={deviceId ? null : relay?.latest} /><Trend rows={rows} range={range} setRange={updateRange} /></div>
    <div className="gas-grid-two">
      <article className="gas-card gas-dark">
        <h2>Penerimaan telemetri</h2>
        <div className="gas-counter-grid">{[['Valid', ing?.accepted], ['Surat mati V1–V6', ing?.rejected], ['Duplikat', ing?.duplicates]].map(([key, value]) => <div key={key}><strong>{count(value)}</strong><small>{key}</small></div>)}</div>
        <p className="gas-muted">{channels.some(Number.isFinite) ? channels.map((v, i) => Number.isFinite(v) ? (adc?.kanal?.[i]?.toUpperCase() || 'S' + String(i).padStart(2, '0')) + ' ' + (adc ? v + ' LSB' : v.toFixed(2) + ' V') : '').filter(Boolean).join(' · ') : 'Ringkasan kanal tersedia saat pembacaan live diterima.'}</p>
      </article>
      <article className="gas-card"><h2>Alarm terbaru</h2>
        {data?.events?.length > 0 && <ul className="gas-list">{data.events.slice(0, 5).map((event) => <li key={event.payload.msg_id}><AlertCircle size={15} /><span><b>{event.payload.jenis}</b> {event.payload.pesan}<small>{date(event.received_at)} UTC · {event.payload.tingkat}</small></span></li>)}</ul>}
        {data?.alarms?.length ? <ul className="gas-list">{data.alarms.slice(0, 5).map((item, index) => <li key={item.received_at + index}><AlertCircle size={15} /><span><b>{item.code}</b> {item.reason}<small>{date(item.received_at)} UTC</small></span></li>)}</ul> : !data?.events?.length && <p className="gas-muted">{data ? 'Belum ada alarm pada periode ini.' : 'Memuat alarm.'}</p>}
      </article>
    </div>
    {registered.size > 0 && <article className="gas-card"><h2>Perangkat terdaftar</h2><ul className="gas-list">
      {[...registered.values()].map((device) => <li key={device.device_id}><Cpu size={16} /><span><b>{device.device_id}</b><small>Firmware {device.fw_version || '—'}</small></span><span className="gas-list-end">{device.online ? 'Daring' : device.state === 'shutdown' ? 'Luring dengan pemberitahuan' : 'Hilang kontak'}</span></li>)}
    </ul></article>}
  </>
}

function setDate(params, name, value) {
  if (value) params.set(name, new Date(value).toISOString())
}

export function GasDatabase() {
  const { status, hasKey, withOperator } = useApp()
  const [filter, setFilter] = useState({ mode: '', synthetic: '', from: '', to: '' })
  const [query, setQuery] = useState('')
  const [dead, setDead] = useState(null)
  const report = usePolling('/iot5/monitor' + query, 8000)
  useEffect(() => { if (!hasKey) setDead(null) }, [hasKey])
  const edit = (key) => (event) => setFilter({ ...filter, [key]: event.target.value })
  const apply = (event) => {
    event.preventDefault()
    const params = new URLSearchParams()
    for (const name of ['mode', 'synthetic']) if (filter[name]) params.set(name, filter[name])
    setDate(params, 'from', filter.from)
    setDate(params, 'to', filter.to)
    setQuery('?' + params)
    setDead(null)
  }
  return <>
    <div className="gas-heading"><div><h1>Database Azure</h1><p>{status?.database?.kind === 'memory' ? 'Mode memori lokal. Data hilang saat backend berhenti.' : 'Log inferensi dan surat mati'}</p></div></div>
    <article className="gas-card">
      <form className="gas-filters" onSubmit={apply}>
        <label>Mode<select value={filter.mode} onChange={edit('mode')}><option value="">Semua</option><option>replay</option><option>live</option></select></label>
        <label>Data<select value={filter.synthetic} onChange={edit('synthetic')}><option value="">Semua</option><option value="false">Nonsintetis</option><option value="true">Sintetis</option></select></label>
        <label>Dari (waktu lokal)<input type="datetime-local" value={filter.from} onChange={edit('from')} /></label>
        <label>Sampai (waktu lokal)<input type="datetime-local" value={filter.to} onChange={edit('to')} /></label>
        <button className="gas-button">Terapkan</button>
      </form>
      {report.error && <p role="alert" className="gas-error">{report.error}</p>}
    </article>
    <article className="gas-card"><div className="gas-card-head"><h2>Log inferensi</h2><span className="gas-pill">{count(report.data?.ingestion?.duplicates)} duplikat dibuang</span></div>
      <p className="gas-muted">Kunci unik Azure SQL <code>(device_id, msg_id)</code> · menampilkan hingga 200 baris terbaru.</p>
      <div className="gas-table"><table><thead><tr>{['Waktu UTC', 'Perangkat', 'Pesan', 'Mode', 'Sintetis', 'Prediksi', 'Keyakinan', 'Cetak'].map((s) => <th key={s}>{s}</th>)}</tr></thead><tbody>
        {report.data?.inference?.map((row) => <tr key={row.payload.device_id + '/' + row.payload.msg_id}><td>{date(row.effective_at)}</td><td>{row.payload.device_id}</td><td className="gas-mono">{row.payload.msg_id}</td><td>{row.payload.mode}</td><td>{String(row.payload.synthetic)}</td><td>{row.payload.label || '—'}</td><td>{percent(confidence(row.payload))}</td><td><PrintAnalysis row={row} /></td></tr>)}
      </tbody></table></div>
      {!report.data?.inference?.length && <p className="gas-muted">Belum ada data pada filter ini.</p>}
    </article>
    <article className="gas-card"><div className="gas-card-head"><h2>Surat mati</h2><button className="gas-button gas-secondary" type="button" onClick={() => withOperator(async () => setDead(await api('/iot5/dead-letters' + query, { operator: true })))}>{hasKey ? 'Muat muatan' : 'Masuk sebagai operator'}</button></div>
      <p className="gas-muted">Alasan V1–V6 · filter waktu berlaku. Mode dan penanda sintetis dapat hilang pada muatan yang ditolak.</p>
      {dead?.map((row, index) => <details key={row.received_at + index} className="gas-dead">
        <summary>{row.code} · {row.reason} · {date(row.received_at)} UTC</summary>
        <p className="gas-muted">{row.topic} · skema {row.expected_version}</p><pre>{row.payload_utf8 ?? row.payload_hex}</pre>
      </details>)}
      {dead && !dead.length && <p className="gas-muted">Tidak ada surat mati pada rentang waktu ini.</p>}
    </article>
  </>
}

export function GasInformation() {
  const report = usePolling('/iot5/report', 30000)
  return <>
    <div className="gas-heading"><div><h1>Informasi</h1><p>Model, kontrak komunikasi dan bukti laporan</p></div></div>
    <div className="gas-grid-two">
      <article className="gas-card"><h2>Model D1 · Python → Rust</h2><p>Model regresi logistik multikelas dengan StandardScaler dan PCA. Bobot int8 diekspor dari Python untuk inferensi ESP32-S3.</p>
        <dl className="gas-data"><div><dt>Dataset</dt><dd>UCI Gas Sensor Array Under Flow Modulation</dd></div><div><dt>Validasi</dt><dd>GroupKFold per batch</dd></div><div className="gas-full"><dt>SHA-256 artefak bobot saat ini</dt><dd className="gas-mono">3caf7e6197be94c248b560e913bdd53779d122d60eab428aac263aa2e7f7ba8a</dd></div></dl>
        <a className="gas-text-link" href="https://doi.org/10.24432/C5BG7G">Dataset UCI <ArrowUpRight size={14} /></a>
      </article>
      <article className="gas-card"><h2>Edge Impulse · pembanding</h2><p>Proyek CoffeeSense D1 memakai Raw data dan classifier Dense untuk percobaan pembanding. Evaluasi ini memakai pembagian yang terlihat di Studio; bandingkan angka setelah protokol lipatan disamakan.</p>
        <a className="gas-text-link" href="https://studio.edgeimpulse.com/studio/1196512">Buka CoffeeSense D1 <ArrowUpRight size={14} /></a>
      </article>
      <article className="gas-card"><h2>MQTT v1.0 dan ThingsBoard</h2>
        <p><code>iot5/&#123;tenant&#125;/&#123;device_id&#125;/telemetry/inference</code> · QoS 1</p>
        <p>Adaptor ThingsBoard memakai <code>v1/devices/me/telemetry</code> dengan nilai JSON dalam kunci <code>iot5_inference</code>. Nama device dipakai untuk memeriksa identitas payload.</p>
      </article>
      <article className="gas-card"><h2>Batas interpretasi</h2><p>Replay menjalankan kembali fitur rekaman UCI. Edit fitur buatan wajib ditandai <code>synthetic=true</code>. Input live menguji alur perangkat dan hanya mendukung klaim akurasi bila tersedia label acuan dan protokol validasi.</p></article>
    </div>
    <article className="gas-card"><h2>Artefak laporan</h2>
      <dl className="gas-data"><div className="gas-full"><dt>SHA-256 manifes uji</dt><dd className="gas-mono">5b95dd66176fd80d26778073c3af8e16d06583862bd76c9feca7149ce69edec2</dd></div>
      <div className="gas-full"><dt>PDF laporan otomatis</dt><dd>{report.data?.verified ? 'SHA-256 cocok dengan manifes · ' + report.data.mode : '[PERLU VERIFIKASI] Belum ada PDF terverifikasi di server.'}</dd></div>
      {report.data?.verified && <div className="gas-full"><dt>SHA-256 PDF</dt><dd className="gas-mono">{report.data.sha256}</dd></div>}
      </dl>
    </article>
  </>
}
