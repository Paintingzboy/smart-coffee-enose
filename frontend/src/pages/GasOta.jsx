import { useRef, useState } from 'react'
import { useApp } from '../lib/app'
import { api } from '../lib/api'
import { usePolling } from '../lib/hooks'

const states = ['IDLE', 'OFFERED', 'DOWNLOADING', 'VERIFYING', 'READY_TO_BOOT', 'REBOOTING', 'SELF_TEST', 'CONFIRMED', 'FAILED', 'ROLLED_BACK']
const terminal = ['IDLE', 'CONFIRMED', 'FAILED', 'ROLLED_BACK']
const date = (value) => value ? new Date(value).toLocaleString('id-ID', { timeZone: 'UTC' }) : '—'

export default function GasOta() {
  const { status, devices, withOperator, toast } = useApp()
  const [device, setDevice] = useState('')
  const [file, setFile] = useState(null)
  const [hash, setHash] = useState('')
  const [version, setVersion] = useState('')
  const [busy, setBusy] = useState(false)
  const generation = useRef(0)
  const target = device.trim()
  const history = usePolling('/iot5/ota/history', 5000)
  const configured = status?.thingsboard?.configured
  const packages = usePolling(configured ? '/ota/packages' : null, 14000)
  const detail = usePolling(configured && target ? '/ota/devices/' + encodeURIComponent(target) : null, 5000)

  async function hashFile(input) {
    const current = ++generation.current
    setFile(input)
    setHash('')
    if (!input) return
    try {
      if (input.size > 0x1f0000) throw new Error('Ukuran file melebihi kapasitas partisi OTA')
      const buffer = await crypto.subtle.digest('SHA-256', await input.arrayBuffer())
      const sha = [...new Uint8Array(buffer)].map((byte) => byte.toString(16).padStart(2, '0')).join('')
      if (current === generation.current) setHash({ sha, file: input })
    } catch (error) {
      toast(error.message, 'danger')
    }
  }

  const upload = (event) => {
    event.preventDefault()
    const campaign = event.nativeEvent.submitter?.value === 'campaign'
    withOperator(async () => {
      setBusy(true)
      try {
        const form = new FormData()
        form.append('file', file)
        form.append('version', version.trim())
        form.append('device_id', target)
        form.append('sha256', hash.sha)
        form.append('assign', 'false')
        const result = await api(campaign ? '/iot5/ota/campaign' : '/ota/upload', { method: 'POST', form, operator: true })
        toast(campaign ? 'Kampanye ' + result.campaign_id + ' dimulai' : 'Firmware ' + result.package.version + ' tersimpan di ThingsBoard')
        packages.refresh()
        history.refresh()
      } finally { setBusy(false) }
    })
  }

  const assign = (pkg) => withOperator(async () => {
    setBusy(true)
    try {
      await api('/ota/assign', { method: 'POST', body: { device_id: target, package_id: pkg.id }, operator: true })
      toast('Kampanye diminta untuk ' + target)
      detail.refresh()
      history.refresh()
    } finally { setBusy(false) }
  })

  const rows = history.data || []
  const latest = [...new Map([...rows].reverse().map((row) => [row.payload.device_id, row])).values()]
  return <>
    <div className="gas-heading"><div><h1>Update OTA</h1><p>Registri firmware, progres kampanye, dan riwayat perangkat</p></div></div>
    <div className="gas-grid-two">
      <article className="gas-card">
        <h2>Unggah firmware</h2>
        <p className="gas-muted">Biner aplikasi ESP32-S3 · SHA-256 diverifikasi ulang oleh backend.</p>
        <form className="gas-filters" onSubmit={upload}>
          <label>Target ThingsBoard<input required value={device} onChange={(e) => setDevice(e.target.value)} list="ota-devices" placeholder="g01-b01" /></label>
          <datalist id="ota-devices">{devices.map((d) => <option key={d.device_id} value={d.device_id} />)}</datalist>
          <label>Versi firmware<input required value={version} placeholder="1.1.0" onChange={(e) => setVersion(e.target.value)} /></label>
          <label>File .bin<input required type="file" accept=".bin" onChange={(e) => hashFile(e.target.files?.[0] || null)} /></label>
          <button className="gas-button gas-secondary" value="upload" disabled={!configured || !target || !version.trim() || !hash || hash.file !== file || busy}>Simpan paket</button>
          <button className="gas-button" value="campaign" disabled={!configured || !target || !version.trim() || !hash || hash.file !== file || busy}>Mulai kampanye v1.0</button>
        </form>
        {hash && hash.file === file && <p className="gas-muted gas-mono">SHA-256 {hash.sha}</p>}
      </article>
      <article className="gas-card">
        <h2>Keadaan perangkat</h2>
        <div className="gas-state-track">{states.map((state) => <strong key={state}>{state}</strong>)}</div>
        {target && detail.data ? <dl className="gas-data">
          <div><dt>Target</dt><dd>{target}</dd></div><div><dt>Versi berjalan</dt><dd>{detail.data.running_version || detail.data.thingsboard?.telemetry?.current_fw_version?.value || '—'}</dd></div>
          <div><dt>Fase ThingsBoard</dt><dd>{detail.data.thingsboard?.telemetry?.fw_state?.value || '—'}</dd></div>
        </dl> : <p className="gas-muted">Pilih ID perangkat untuk memeriksa firmware yang sedang berjalan.</p>}
      </article>
    </div>
    <article className="gas-card"><h2>Progres per perangkat</h2>
      {latest.length ? <ul className="gas-list">{latest.map(({ payload: p, received_at: at }) => {
        const age = Math.max(0, Math.floor((Date.now() - Date.parse(at)) / 1000))
        const stalled = !terminal.includes(p.state) && age >= 90
        return <li key={p.device_id}><span><b>{p.device_id} · {p.state}</b><small>{p.chunk_diterima}/{p.chunk_total} chunk · {age} dtk sejak status · {p.fw_version_berjalan} → {p.fw_version_sasaran}</small></span>
          <span className="gas-list-end">{stalled ? 'Mandek' : p.alasan || p.campaign_id}</span></li>
      })}</ul> : <p className="gas-muted">{history.error || 'Menunggu telemetry OTA v1.0 dari firmware.'}</p>}
    </article>
    <article className="gas-card"><h2>Registri paket ThingsBoard</h2>
      <div className="gas-table"><table><thead><tr><th>Versi</th><th>File</th><th>SHA-256</th><th>Kampanye</th></tr></thead>
        <tbody>{packages.data?.map((pkg) => <tr key={pkg.id}><td>{pkg.version}</td><td>{pkg.file_name || pkg.title}</td><td className="gas-mono">{pkg.checksum || '—'}</td>
          <td><button type="button" className="gas-button gas-secondary" disabled={busy || !target || !pkg.has_data} onClick={() => assign(pkg)}>Jalankan untuk {target || 'target'}</button></td></tr>)}</tbody>
      </table></div>
      {!packages.data?.length && <p className="gas-muted">{packages.error || 'Belum ada firmware yang tersedia.'}</p>}
    </article>
    <article className="gas-card"><h2>Riwayat OTA</h2><p className="gas-muted">Mencakup FAILED dan ROLLED_BACK yang dilaporkan perangkat.</p>
      <div className="gas-table"><table><thead><tr>{['Waktu UTC', 'Kampanye', 'Perangkat', 'Status', 'Chunk', 'Alasan'].map((label) => <th key={label}>{label}</th>)}</tr></thead>
        <tbody>{rows.map(({ payload: p, received_at: at }) => <tr key={p.device_id + p.msg_id}><td>{date(at)}</td><td>{p.campaign_id}</td><td>{p.device_id}</td><td>{p.state}</td><td>{p.chunk_diterima}/{p.chunk_total}</td><td>{p.alasan || '—'}</td></tr>)}</tbody>
      </table></div>
    </article>
  </>
}
