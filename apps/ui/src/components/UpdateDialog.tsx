import { Download, RefreshCw } from 'lucide-react'
import { groupChangelog } from '../lib/changelog'
import { act } from '../lib/act'
import { invoke } from '../lib/bridge'
import { appVersion } from '../lib/format'
import { useT } from '../lib/i18n'
import { useStore } from '../lib/store'
import { Counter } from './Counter'
import { Logo } from './Logo'
import { Button, Dialog } from './ui'

/** Fortschrittsbalken. `null`: Es läuft etwas, aber ohne Prozentzahl. */
export function Bar({ value, label }: { value: number | null; label: string }) {
  return (
    <div className="h-1.5 overflow-hidden rounded-full bg-line/10" role="progressbar" aria-label={label} aria-valuemin={0} aria-valuemax={100} aria-valuenow={value === null ? undefined : Math.round(value)}>
      {value === null ? <div className="indeterminate h-full w-2/5 rounded-full bg-accent" /> : <div className="h-full w-full origin-left rounded-full bg-accent transition-transform duration-500 ease-spring" style={{ transform: `scaleX(${Math.max(0, Math.min(100, value)) / 100})` }} />}
    </div>
  )
}

/** Neue Version: erst eine Karte unten rechts, beim Installieren ein Dialog mit Countdown. */
export function UpdateDialog() {
  const t = useT()
  const u = useStore((s) => s.updater)
  const dismissed = useStore((s) => s.dismissedVersion)
  const page = useStore((s) => s.page)
  if (!u?.version) return null
  if (u.phase === 'available' || u.phase === 'downloading' || u.phase === 'ready') return dismissed === u.version || page === 'updates' ? null : <UpdateToast />
  if (u.phase !== 'countdown' && u.phase !== 'installing') return null
  const left = u.secondsLeft ?? 0
  return (
    <Dialog label={t('upd.title.installing')} onClose={() => {}} locked width={420} data-update-live={u.phase}>
      <div className="p-7 text-center">
        <span className="inline-block"><Logo size={56} id="upd" /></span>
        <h2 className="mt-4 text-[21px] font-bold tracking-[-0.02em]">{t('upd.title.installing')}</h2>
        <p className="mt-1 font-mono text-[13px] text-muted">{appVersion(u.currentVersion)} → <span className="text-accent">{appVersion(u.version)}</span></p>
        {u.phase === 'countdown'
          ? <><div className="mt-6 text-[52px] font-bold leading-none tracking-[-0.03em]"><Counter value={left} /></div><p className="mt-3 text-[13px] text-muted" role="status">{t('upd.countdown', { s: left })}</p><Button variant="ghost" className="mt-5" onClick={() => void act(() => invoke('updater.skipCountdown'))}>{t('upd.skip')}</Button></>
          : <><div className="mt-6"><Bar value={null} label={t('upd.installing')} /></div><p className="mt-3 text-[13px] text-muted" role="status">{t('upd.sub.installing')}</p></>}
      </div>
    </Dialog>
  )
}

/** Karte unten rechts: neue Version, Kurzfassung der Änderungen, Fortschritt direkt darin. */
export function UpdateToast() {
  const t = useT()
  const u = useStore((s) => s.updater)
  const channel = useStore((s) => s.settings.updates.channel)
  const dismiss = useStore((s) => s.dismiss)
  const setPage = useStore((s) => s.setPage)
  if (!u?.version) return null
  const v = u.version
  const items = groupChangelog(u.notes ?? '').flatMap((g) => g.items).slice(0, 3)
  const p = Math.round(u.percent ?? 0)
  const ready = u.phase === 'ready'
  return (
    <aside role="region" aria-label={t('upd.dialog.title')} data-update-card className="mat-sheet sheet-in fixed bottom-5 right-5 z-40 w-[360px] max-w-[calc(100vw-40px)] rounded-card p-5">
      <div className="flex items-center gap-3">
        <Logo size={38} id="updcard" />
        <div className="min-w-0 flex-1"><h3 className="text-[14.5px] font-semibold leading-snug">{t('upd.popup.title', { v: appVersion(v) })}</h3><p className="text-[12px] text-muted">{t('upd.popup.sub', { c: appVersion(u.currentVersion), k: channel === 'beta' ? 'Beta' : 'Stable' })}</p></div>
      </div>
      {items.length > 0 && <ul className="mt-3 space-y-1 text-[12.5px] text-dim">{items.map((it, i) => <li key={i} className="line-clamp-1">{it}</li>)}</ul>}
      {u.phase !== 'available' && <div className="mt-3.5"><Bar value={ready ? 100 : p} label={t('upd.title.downloading')} /><p className="mt-1.5 text-[12px] tabular-nums text-muted">{ready ? t('upd.sub.ready') : `${t('upd.popup.loading', { p })}${u.bytesPerSecond ? ` · ${(u.bytesPerSecond / 1048576).toFixed(1)} MB/s` : ''}`}</p></div>}
      <div className="mt-4 flex items-center gap-2">
        <Button variant="plain" size="sm" className="-ml-2.5 mr-auto !h-8" onClick={() => setPage('updates')}>{t('upd.popup.details')}</Button>
        <Button variant="ghost" size="sm" className="!h-8" onClick={() => dismiss(v)}>{t(u.phase === 'downloading' ? 'upd.background' : 'upd.dialog.later')}</Button>
        {u.phase === 'available' && <Button size="sm" className="!h-8" onClick={() => void act(() => invoke('updater.download'))}><Download size={14} strokeWidth={2} />{t('upd.dialog.now')}</Button>}
        {ready && <Button size="sm" className="!h-8" onClick={() => void act(() => invoke('updater.installNow'))}><RefreshCw size={14} strokeWidth={2} />{t('upd.dialog.restart')}</Button>}
      </div>
    </aside>
  )
}
