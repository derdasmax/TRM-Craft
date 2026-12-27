import { Minus, Square, Copy, X } from 'lucide-react'
import { useEffect, useState } from 'react'
import { invoke, onEvent } from '../lib/bridge'
import { useT } from '../lib/i18n'
import { useStore } from '../lib/store'

function Logo() {
  return <img src="./logo.svg" alt="" width={20} height={20} className="rounded-[5px]" aria-hidden draggable={false} data-tauri-drag-region />
}

/** Kleine Fortschrittsanzeige, solange ein Update im Hintergrund lädt. */
function UpdatePill() {
  const t = useT()
  const u = useStore((s) => s.updater)
  const dismissed = useStore((s) => s.dismissedVersion)
  const show = useStore((s) => s.dismiss)
  if (u?.phase !== 'downloading' || !u.version || dismissed !== u.version) return null
  const p = Math.round(u.percent ?? 0)
  return (
    <button onClick={() => show('')} title={t('upd.title.downloading')} className="no-drag relative ml-4 inline-flex h-6 items-center gap-2 overflow-hidden rounded-full bg-raised/70 px-3 text-[11.5px] text-fg">
      <span className="absolute inset-y-0 left-0 bg-accent/25 transition-[width] duration-500" style={{ width: `${p}%` }} />
      <span className="relative tabular-nums">{t('upd.pill', { p })}</span>
    </button>
  )
}

/** „Fernzugriff aktiv“ in der Titelleiste, solange die API läuft. Warnfarbe, wenn der Tunnel getrennt ist. */
function RemoteBadge() {
  const t = useT()
  const r = useStore((s) => s.remote)
  const setPage = useStore((s) => s.setPage)
  if (!r?.enabled || !r.listening) return null
  const down = r.mode === 'tunnel' && !!r.tunnel.host && r.tunnel.phase !== 'connected' && !r.tunnel.serviceInstalled
  const label = down ? t('rm.bar.down') : t('rm.bar.active')
  return (
    <button onClick={() => setPage('settings')} title={r.publicUrl ?? label} className="no-drag mr-3 inline-flex h-6 items-center gap-1.5 rounded-full px-2.5 text-[11.5px] text-dim transition-colors hover:text-fg">
      <span className={`h-1.5 w-1.5 rounded-full ${down ? 'bg-warn' : 'bg-accent'}`} aria-hidden />
      <span className="hidden sm:inline" role="status">{label}</span>
    </button>
  )
}

export function TitleBar() {
  const t = useT()
  const [max, setMax] = useState(false)
  const version = useStore((x) => x.info?.version ?? '')
  useEffect(() => {
    invoke('window.isMaximized').then(setMax)
    return onEvent('window.maximized', setMax)
  }, [])
  const btn = 'no-drag grid h-full w-12 place-items-center text-muted transition-colors duration-150 hover:bg-raised hover:text-fg'
  return (
    <header data-tauri-drag-region className="drag flex h-10 shrink-0 items-center justify-between border-b border-line/[0.06] bg-side" onDoubleClick={() => invoke('window.toggleMaximize')}>
      <div data-tauri-drag-region className="flex items-center gap-2.5 pl-4">
        <Logo />
        <span data-tauri-drag-region className="font-display text-[13px] font-semibold tracking-tight">TRM-Craft</span>
        <span data-tauri-drag-region className="font-mono text-[11.5px] text-muted">v{version}</span>
        <UpdatePill />
      </div>
      <div className="flex h-full items-center" onDoubleClick={(e) => e.stopPropagation()}>
        <RemoteBadge />
        <button className={btn} aria-label={t('win.minimize')} onClick={() => invoke('window.minimize')}><Minus size={15} strokeWidth={1.75} /></button>
        <button className={btn} aria-label={t('win.maximize')} onClick={() => invoke('window.toggleMaximize')}>
          {max ? <Copy size={12} strokeWidth={1.75} /> : <Square size={12} strokeWidth={1.75} />}
        </button>
        <button className={`${btn} hover:!bg-danger hover:!text-white`} aria-label={t('win.close')} onClick={() => invoke('window.close')}><X size={16} strokeWidth={1.75} /></button>
      </div>
    </header>
  )
}
