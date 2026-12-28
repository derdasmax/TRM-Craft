import clsx from 'clsx'
import { Copy, Minus, Plus, Square, X } from 'lucide-react'
import { useEffect, useState } from 'react'
import { invoke, onEvent } from '../lib/bridge'
import { useT, type Key } from '../lib/i18n'
import { useStore, type Page } from '../lib/store'
import { PerfCapsule } from './PerfCapsule'

const run = (c: 'window.minimize' | 'window.toggleMaximize' | 'window.close') => void invoke(c).catch((e) => console.error(c, e))

/** Kleine Fortschrittsanzeige, solange ein Update im Hintergrund lädt. */
function UpdatePill() {
  const t = useT()
  const u = useStore((s) => s.updater)
  const dismissed = useStore((s) => s.dismissedVersion)
  const show = useStore((s) => s.dismiss)
  if (u?.phase !== 'downloading' || !u.version || dismissed !== u.version) return null
  const p = Math.round(u.percent ?? 0)
  return (
    <button onClick={() => show('')} title={t('upd.title.downloading')} className="press no-drag relative inline-flex h-8 items-center overflow-hidden rounded-full bg-line/[0.07] px-3 text-[12px] font-medium">
      <span className="absolute inset-0 origin-left bg-accent/20 transition-transform duration-500" style={{ transform: `scaleX(${p / 100})` }} />
      <span className="relative tabular-nums">{t('upd.pill', { p })}</span>
    </button>
  )
}

/** Fernzugriff: „TRM-Seite verbunden“, sobald dort jemand angemeldet ist. Warnfarbe, wenn der Tunnel getrennt ist. */
function RemoteBadge() {
  const t = useT()
  const r = useStore((s) => s.remote)
  if (!r?.enabled || !r.listening) return null
  const down = r.mode === 'tunnel' && !!r.tunnel.host && r.tunnel.phase !== 'connected' && !r.tunnel.serviceInstalled
  const label = t(down ? 'rm.bar.down' : r.sessions.length ? 'rm.bar.connected' : 'rm.bar.active')
  return (
    <button onClick={() => { useStore.setState({ page: 'settings', settingsSection: 'netzwerk' }) }} title={r.publicUrl ? `${label} · ${r.publicUrl}` : label} data-remote-badge className="press no-drag flex h-8 items-center gap-2 rounded-full px-3 text-[12.5px] font-medium text-dim hover:bg-line/[0.07] hover:text-fg compact:px-2.5">
      <span className={clsx('h-2 w-2 shrink-0 rounded-full', down ? 'bg-warn' : 'bg-accent')} aria-hidden />
      <span className="compact:sr-only" role="status">{label}</span>
    </button>
  )
}

const TITLES: Record<Exclude<Page, 'server'>, Key> = { dashboard: 'nav.dashboard', problems: 'nav.problems', network: 'nav.network', updates: 'nav.updates', mods: 'nav.mods', settings: 'nav.settings', diagnose: 'nav.diagnose', storage: 'nav.storage', security: 'nav.security', statistics: 'nav.statistics' }

/** Titelleiste über dem Inhalt. Beim Scrollen übernimmt sie den Titel der Seite, kompakt steht er immer dort. */
export function TitleBar({ scrolled }: { scrolled: boolean }) {
  const t = useT()
  const [max, setMax] = useState(false)
  const page = useStore((s) => s.page)
  const server = useStore((s) => (s.page === 'server' && s.selected ? s.servers[s.selected]?.name : undefined))
  const setWizard = useStore((s) => s.setWizard)
  useEffect(() => {
    invoke('window.isMaximized').then((m) => setMax(!!m)).catch(() => {})
    return onEvent('window.maximized', setMax)
  }, [])
  const key = page === 'server' ? null : TITLES[page]
  const title = server ?? (key ? t(key) : t('nav.server'))
  const win = 'no-drag grid h-full w-[46px] place-items-center text-muted hover:bg-line/10 hover:text-fg active:bg-line/[0.16]'
  return (
    <header data-titlebar data-tauri-drag-region style={{ '--bar-line': scrolled ? 0.07 : 0 } as React.CSSProperties} className={clsx('drag bar-edge absolute inset-x-0 top-0 z-30 flex h-[52px] items-center gap-2 pl-8 compact:pl-5', scrolled && 'mat-bar')} onDoubleClick={(e) => { if (e.target === e.currentTarget) run('window.toggleMaximize') }}>
      <div data-tauri-drag-region aria-hidden={!scrolled} className={clsx('pointer-events-none min-w-0 flex-1 truncate text-[14px] font-semibold transition-opacity duration-200', scrolled ? 'opacity-100' : 'opacity-0 compact:opacity-100')}>{title}</div>
      <UpdatePill />
      <PerfCapsule />
      <RemoteBadge />
      <button onClick={() => setWizard(true)} data-new-server aria-label={t('bar.new')} title={`${t('bar.new')} (${t('side.key')} N)`} className="press no-drag flex h-8 shrink-0 items-center gap-1.5 rounded-full bg-accent px-3.5 text-[13px] font-semibold text-accent-fg hover:bg-accent/90 compact:w-8 compact:justify-center compact:px-0"><Plus size={16} strokeWidth={2.4} /><span className="compact:hidden">{t('bar.new')}</span></button>
      <div className="ml-1 flex h-full shrink-0">
        <button className={win} aria-label={t('win.minimize')} onClick={() => run('window.minimize')}><Minus size={16} strokeWidth={1.75} /></button>
        <button className={win} aria-label={t('win.maximize')} onClick={() => run('window.toggleMaximize')}>{max ? <Copy size={12} strokeWidth={1.75} className="-scale-x-100" /> : <Square size={12} strokeWidth={1.75} />}</button>
        <button className={`${win} hover:!bg-[#C42B1C] hover:!text-white`} aria-label={t('win.close')} onClick={() => run('window.close')}><X size={17} strokeWidth={1.75} /></button>
      </div>
    </header>
  )
}
