import { CloudOff, Cpu, RefreshCw, Rocket, RotateCcw, Upload } from 'lucide-react'
import { useState } from 'react'
import { PageHeader } from '../components/Chrome'
import { Badge, Empty, KV, Panel, Progress, Spinner } from '../components/ui'
import { useApp } from '../lib/app'
import { usePolling } from '../lib/hooks'
import { api } from '../lib/api'
import { ago, bytes, dateTime, duration, fmt, timeOnly } from '../lib/format'
import { DEVICE_STATES } from '../lib/sensors'

const FW_STATES = {
  DOWNLOADING: ['Mengunduh firmware', 'live', 0.35],
  DOWNLOADED: ['Unduhan selesai', 'live', 0.7],
  VERIFIED: ['Checksum terverifikasi', 'live', 0.8],
  UPDATING: ['Menulis & restart', 'live', 0.9],
  UPDATED: ['Berhasil diperbarui', 'ok', 1],
  FAILED: ['Gagal', 'danger', 1],
}

export default function DevicesPage() {
  const { devices, deviceId, setDeviceId, withOperator, toast, status } = useApp()
  const dev = devices.find((d) => d.device_id === deviceId)
  const ota = usePolling(deviceId ? `/ota/devices/${encodeURIComponent(deviceId)}` : null, 5000)
  const pkgs = usePolling(status?.thingsboard?.configured ? '/ota/packages' : null, 30000)
  const [file, setFile] = useState(null)
  const [version, setVersion] = useState('')
  const [title, setTitle] = useState('')
  const [uploading, setUploading] = useState(false)

  const command = (kind, message) => withOperator(async () => {
    await api(`/devices/${encodeURIComponent(deviceId)}/commands`, {
      method: 'POST',
      body: { type: kind },
      operator: true,
    })
    toast(message)
  })

  const uploadFirmware = (event) => {
    event.preventDefault()
    withOperator(async () => {
      setUploading(true)
      try {
        const form = new FormData()
        form.append('file', file)
        form.append('version', version.trim())
        form.append('device_id', deviceId)
        if (title.trim()) form.append('title', title.trim())
        form.append('assign', 'true')
        await api('/ota/upload', { method: 'POST', form, operator: true })
        toast(`Firmware ${version} diunggah dan di-assign ke ${deviceId}`)
        setFile(null)
        setVersion('')
        pkgs.refresh()
        ota.refresh()
      } finally {
        setUploading(false)
      }
    })
  }

  const assign = (pkg) => withOperator(async () => {
    await api('/ota/assign', {
      method: 'POST',
      body: { device_id: deviceId, package_id: pkg.id },
      operator: true,
    })
    toast(`${pkg.title} ${pkg.version} di-assign ke ${deviceId}`)
    ota.refresh()
  })

  const tbTelemetry = ota.data?.thingsboard?.telemetry
  const tbState = tbTelemetry?.fw_state?.value
  const fwState = FW_STATES[tbState]
  const devOta = ota.data?.progress
  const otaProgress = devOta?.state && devOta.state !== 'IDLE'
    ? (devOta.progress ?? 0)
    : (fwState?.[2] ?? 0)
  const tbConfigured = status?.thingsboard?.configured
  const st = DEVICE_STATES[dev?.state] || { label: dev?.state || 'Unknown', tone: 'neutral' }

  return (
    <>
      <PageHeader title="Perangkat & OTA">Status ESP32-S3, firmware berjalan, dan distribusi pembaruan firmware.</PageHeader>
      <div className="mx-auto max-w-7xl space-y-6 px-4 py-6 sm:px-6">
        {!devices.length ? (
          <Panel>
            <Empty icon={Cpu} title="Belum ada perangkat terhubung">
              Nyatakan kredensial WiFi/MQTT saat build, lalu flash firmware dan tunggu heartbeat pertama.
            </Empty>
          </Panel>
        ) : (
          <div className="flex gap-3 overflow-x-auto pb-1">
            {devices.map((d) => (
              <button
                key={d.device_id}
                type="button"
                onClick={() => setDeviceId(d.device_id)}
                className={`panel min-w-[190px] p-3 text-left ${d.device_id === deviceId ? 'border-roast ring-2 ring-roast/20' : ''}`}
              >
                <p className="font-medium">{d.device_id}</p>
                <p className="mt-1 text-xs text-ink-soft">fw {d.fw_version || '—'} · {ago(d.seconds_since_seen)}</p>
                <Badge className="mt-2" tone={d.online ? (DEVICE_STATES[d.state]?.tone || 'neutral') : 'danger'} dot>
                  {d.online ? (DEVICE_STATES[d.state]?.label || d.state) : 'Offline'}
                </Badge>
              </button>
            ))}
          </div>
        )}

        {dev && (
          <div className="grid grid-cols-1 gap-6 lg:grid-cols-2">
            <Panel title={`Detail ${dev.device_id}`} actions={<Badge tone={dev.online ? st.tone : 'danger'} dot>{dev.online ? st.label : 'Offline'}</Badge>}>
              <KV items={[
                ['Firmware', `${dev.fw_title || ''} v${dev.fw_version || '—'}`],
                ['IP address', dev.ip],
                ['MAC address', dev.mac],
                ['Uptime', duration(dev.uptime_s)],
                ['Sinyal WiFi', dev.rssi != null ? `${dev.rssi} dBm` : null],
                ['Heap bebas', bytes(dev.free_heap)],
                ['Heap minimum', bytes(dev.min_free_heap)],
                ['Terakhir terlihat', ago(dev.seconds_since_seen)],
                ['Pertama terlihat', dateTime(dev.first_seen)],
              ]} />
              {dev.last_error && <p className="mt-3 rounded-lg bg-danger-light p-3 text-sm text-danger">{dev.last_error}</p>}
              <div className="mt-4 flex flex-wrap gap-2">
                <button
                  type="button"
                  className="btn-ghost"
                  disabled={!dev.online}
                  onClick={() => command('check_ota', 'Perangkat diminta memeriksa firmware baru')}
                ><RefreshCw className="h-4 w-4" />Cek firmware</button>
                <button
                  type="button"
                  className="btn-ghost"
                  disabled={!dev.online}
                  onClick={() => window.confirm(`Restart ${dev.device_id}?`) && command('reboot', 'Perintah restart dikirim')}
                ><RotateCcw className="h-4 w-4" />Restart</button>
              </div>
            </Panel>

            <Panel title="Status OTA" subtitle={status?.thingsboard?.url}>
              {!tbConfigured ? (
                <Empty icon={CloudOff} title="ThingsBoard belum dikonfigurasi">
                  Konfigurasikan URL dan kredensial server di environment Railway.
                </Empty>
              ) : (
                <div className="space-y-4">
                  <KV items={[
                    ['Versi berjalan', ota.data?.running_version || dev.fw_version],
                    ['Versi di ThingsBoard', tbTelemetry?.current_fw_version?.value],
                    ['State terakhir', tbTelemetry?.fw_state?.value || '—'],
                    ['Waktu state', tbTelemetry?.fw_state?.ts ? timeOnly(tbTelemetry.fw_state.ts) : '—'],
                  ]} />
                  <div>
                    <div className="mb-1 flex justify-between text-sm">
                      <span className="text-ink-soft">{fwState?.[0] || devOta?.message || 'Tidak ada pembaruan berjalan'}</span>
                      <span className="num">{fmt(otaProgress * 100, 0)}%</span>
                    </div>
                    <Progress
                      value={otaProgress}
                      tone={tbState === 'FAILED' ? 'danger' : tbState === 'UPDATED' ? 'bean' : 'signal'}
                      label="Progres OTA"
                    />
                  </div>
                  {tbTelemetry?.fw_error?.value && tbState === 'FAILED' && (
                    <p className="rounded-lg bg-danger-light p-3 text-sm text-danger">{tbTelemetry.fw_error.value}</p>
                  )}
                </div>
              )}
            </Panel>

            {tbConfigured && (
              <Panel title="Unggah firmware" className="lg:col-span-2">
                <form onSubmit={uploadFirmware} className="grid gap-4 lg:grid-cols-[1.4fr_1fr_1fr_auto] lg:items-end">
                  <label>
                    <span className="label">File firmware (.bin)</span>
                    <input type="file" accept=".bin" className="field file:mr-3 file:rounded-md file:border-0 file:bg-bench file:px-3 file:py-1" onChange={(e) => setFile(e.target.files?.[0] || null)} />
                  </label>
                  <label><span className="label">Versi</span><input className="field" placeholder="1.0.2" value={version} onChange={(e) => setVersion(e.target.value)} /></label>
                  <label><span className="label">Judul paket</span><input className="field" placeholder={status?.fw_title} value={title} onChange={(e) => setTitle(e.target.value)} /></label>
                  <button type="submit" className="btn-primary" disabled={!file || !version.trim() || uploading}>
                    {uploading ? <Spinner /> : <Rocket className="h-4 w-4" />}Unggah
                  </button>
                </form>
              </Panel>
            )}

            {tbConfigured && (
              <Panel title="Paket firmware" className="lg:col-span-2">
                {pkgs.loading && !pkgs.data ? (
                  <Spinner />
                ) : !pkgs.data?.length ? (
                  <p className="text-sm text-ink-soft">{pkgs.error || 'Belum ada paket firmware.'}</p>
                ) : (
                  <div className="overflow-x-auto">
                    <table className="table-base">
                      <thead><tr><th>Judul</th><th>Versi</th><th>Ukuran</th><th>Dibuat</th><th></th></tr></thead>
                      <tbody>
                        {pkgs.data.map((pkg) => (
                          <tr key={pkg.id}>
                            <td>{pkg.title}</td>
                            <td className="num font-medium">{pkg.version}</td>
                            <td className="num">{bytes(pkg.data_size)}</td>
                            <td className="num">{pkg.created_time ? dateTime(pkg.created_time) : '—'}</td>
                            <td><button type="button" className="btn-ghost py-1" disabled={!pkg.has_data} onClick={() => assign(pkg)}><Upload className="h-3.5 w-3.5" />Assign</button></td>
                          </tr>
                        ))}
                      </tbody>
                    </table>
                  </div>
                )}
              </Panel>
            )}
          </div>
        )}
      </div>
    </>
  )
}
