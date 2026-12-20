import { useEffect, useState } from 'react'
import { Lock, LockOpen } from 'lucide-react'
import { AppProvider, useApp } from './lib/app'
import { setOperatorKey } from './lib/api'
import { OperatorDialog, Toasts } from './components/Chrome'
import { GasMonitoring, GasDatabase, GasInformation } from './pages/GasPages'
import GasOta from './pages/GasOta'
import './gas.css'

const PAGES = {
  '/dashboard': ['Monitoring', GasMonitoring],
  '/ota': ['Update OTA', GasOta],
  '/database': ['Database Azure', GasDatabase],
  '/about': ['Informasi', GasInformation],
}

function readRoute() {
  const hash = window.location.hash.slice(1)
  if (hash === '/devices') return '/ota'
  if (hash === '/replay') return '/about'
  return Object.hasOwn(PAGES, hash) ? hash : '/dashboard'
}

function GasApp() {
  const [route, setRoute] = useState(readRoute)
  const [label, Page] = PAGES[route]
  const { status, statusError, hasKey, setHasKey, setOperatorOpen } = useApp()

  useEffect(() => {
    const onHash = () => { setRoute(readRoute()); window.scrollTo(0, 0) }
    window.addEventListener('hashchange', onHash)
    return () => window.removeEventListener('hashchange', onHash)
  }, [])
  useEffect(() => {
    document.title = label + ' — MONITORING GAS'
  }, [label])

  const operator = () => {
    if (!hasKey) { setOperatorOpen(true); return }
    setOperatorKey('')
    setHasKey(false)
  }

  return (
    <div className="gas-app">
      <header className="gas-topbar">
        <div className="gas-topbar-inner">
          <a className="gas-brand" href="#/dashboard">MONITORING GAS <i /><small>ESP32-S3 / UCI D1</small></a>
          <nav aria-label="Menu utama" className="gas-nav">
            {Object.entries(PAGES).map(([path, [name]]) => <a key={path} href={'#' + path} aria-current={path === route ? 'page' : undefined}>{name}</a>)}
          </nav>
          <div className="gas-topbar-tools">
            {status?.backend?.server_time && !statusError && <time dateTime={status.backend.server_time}>UTC {status.backend.server_time.slice(11, 19)}</time>}
            <button type="button" onClick={operator} className="gas-icon-button" aria-label={hasKey ? 'Kunci operator' : 'Masuk sebagai operator'} title={hasKey ? 'Kunci operator' : 'Masuk sebagai operator'}>{hasKey ? <LockOpen size={17} /> : <Lock size={17} />}</button>
          </div>
        </div>
      </header>
      <main className="gas-main"><Page /></main>
      <OperatorDialog />
      <Toasts />
    </div>
  )
}

export default function App() {
  return <AppProvider><GasApp /></AppProvider>
}
