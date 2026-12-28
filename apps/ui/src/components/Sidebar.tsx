import { ChartColumn, FlaskConical, Download, Globe, LayoutDashboard, Package, Search, Settings, TriangleAlert, type LucideIcon } from 'lucide-react'
import { memo, useCallback, useRef } from 'react'
import clsx from 'clsx'
import type { ServerStatus } from '@trm/core'
import { useStore, type Page } from '../lib/store'
import { useT, type Key } from '../lib/i18n'
import { useRenderCount } from '../lib/renderDebug'
import { toggleShell } from '../lib/shell'
import { useServerIds } from '../lib/servers'
import { appVersion } from '../lib/format'
import { ActivePill } from './ui'
import { Logo } from './Logo'
import { ServerIcon } from './ServerIcon'

type Item = { id: Page; icon: LucideIcon; label: Key }

const items: Item[] = [
  { id: 'dashboard', icon: LayoutDashboard, label: 'nav.dashboard' },
  { id: 'problems', icon: TriangleAlert, label: 'nav.problems' },
  { id: 'network', icon: Globe, label: 'nav.network' },
  { id: 'updates', icon: Download, label: 'nav.updates' },
  { id: 'mods', icon: Package, label: 'nav.mods' },
  { id: 'statistics', icon: ChartColumn, label: 'nav.statistics' },
]
const settingsItem: Item = { id: 'settings', icon: Settings, label: 'nav.settings' }

/** Farbe des Punkts: grün läuft, gelb ist unterwegs, rot abgestürzt, grau aus. */
export const dotTone: Record<ServerStatus, string> = { running: 'bg-accent', starting: 'bg-warn', stopping: 'bg-warn', crashed: 'bg-danger', stopped: 'bg-quiet/70' }

const entry = 'press no-drag group relative flex h-9 w-full shrink-0 items-center gap-3 rounded-[11px] px-3 text-left text-[13.5px] outline-offset-[-2px] compact:h-11 compact:w-11 compact:justify-center compact:px-0'

/** Ein Eintrag. Oberste Ebene und memo: Live-Werte bauen ihn nie neu auf. */
const NavButton = memo(function NavButton({ it, active, count = 0, dot, onGo }: { it: Item; active: boolean; count?: number; dot?: boolean; onGo: (p: Page) => void }) {
  const t = useT()
  const name = t(it.label)
  return (
    <button onClick={() => onGo(it.id)} aria-current={active ? 'page' : undefined} data-nav={it.id} title={name} aria-label={count ? `${name} (${count})` : name} className={clsx(entry, active ? 'font-semibold text-accent' : 'font-medium text-dim hover:bg-line/[0.05] hover:text-fg')}>
      <it.icon size={18} strokeWidth={active ? 2 : 1.8} className="shrink-0" />
      <span className="min-w-0 flex-1 truncate compact:hidden">{name}</span>
      {count > 0 && <span className="grid h-[18px] min-w-[18px] place-items-center rounded-full bg-warn/20 px-1.5 text-[11px] font-bold tabular-nums text-warn compact:absolute compact:right-0.5 compact:top-0.5 compact:h-4 compact:min-w-4 compact:bg-warn compact:px-1 compact:text-[10px] compact:text-bg">{count > 99 ? '99+' : count}</span>}
      {dot && <span className="h-2 w-2 rounded-full bg-accent compact:absolute compact:right-1.5 compact:top-1.5" aria-hidden />}
    </button>
  )
})

/** Ein Server in der Liste. Hört nur auf seinen eigenen Stand. */
const ServerButton = memo(function ServerButton({ id }: { id: string }) {
  const t = useT()
  const s = useStore((x) => x.servers[id])
  const active = useStore((x) => x.page === 'server' && x.selected === id)
  const open = useStore((x) => x.openServer)
  if (!s) return null
  const n = s.players.length
  const status = t(`srv.status.${s.sleeping && s.status === 'stopped' ? 'sleeping' : s.status}` as Key)
  return (
    <button onClick={() => open(id)} aria-current={active ? 'page' : undefined} data-server={id} title={`${s.name} · ${status}`} className={clsx(entry, active ? 'font-semibold text-accent' : 'font-medium text-dim hover:bg-line/[0.05] hover:text-fg')}>
      <span className={clsx('ml-[5px] mr-[5px] h-2 w-2 shrink-0 rounded-full compact:hidden', dotTone[s.status], s.status === 'running' && 'live-dot')} aria-hidden />
      <span className="relative hidden compact:block"><ServerIcon name={s.name} size={28} /><span className={clsx('absolute -bottom-0.5 -right-0.5 h-2.5 w-2.5 rounded-full ring-2 ring-[rgb(var(--side))]', dotTone[s.status])} aria-hidden /></span>
      <span className="min-w-0 flex-1 truncate compact:hidden">{s.name}</span>
      {s.testOf && <FlaskConical size={13} strokeWidth={2} className="shrink-0 text-muted compact:hidden" aria-label={t('side.test')} />}
      <span className="sr-only">{status}</span>
      {s.status === 'running' && <span className="text-[12px] tabular-nums text-muted compact:hidden" aria-label={`${n} ${t('srv.players')}`}>{n}</span>}
    </button>
  )
})

export const Sidebar = memo(function Sidebar() {
  useRenderCount('Sidebar')
  const t = useT()
  const page = useStore((s) => s.page)
  const selected = useStore((s) => s.selected)
  const setPage = useStore((s) => s.setPage)
  const setPalette = useStore((s) => s.setPalette)
  const version = useStore((s) => s.info?.version ?? '')
  const phase = useStore((s) => s.updater?.phase)
  const problems = useStore((s) => Object.values(s.problemCounts).reduce((a, b) => a + b, 0))
  const shell = useStore((s) => s.shell)
  const ids = useServerIds()
  const list = useRef<HTMLDivElement>(null)
  const hasUpdate = phase === 'available' || phase === 'downloading' || phase === 'ready'
  const go = useCallback((p: Page) => setPage(p), [setPage])
  const active = `${page}:${page === 'server' ? selected : ''}:${shell}:${ids.length}`
  return (
    <nav className="mat-side relative z-20 flex h-full w-[248px] shrink-0 flex-col border-r border-line/[0.06] transition-[width] duration-[380ms] ease-spring compact:w-16" aria-label="Navigation">
      <div data-tauri-drag-region className="drag flex h-[60px] shrink-0 items-center px-4 compact:justify-center compact:px-0">
        <button onClick={toggleShell} title={t(shell === 'large' ? 'side.collapse' : 'side.expand')} aria-label={t(shell === 'large' ? 'side.collapse' : 'side.expand')} data-brand className="press no-drag flex min-w-0 items-center gap-2.5 rounded-[12px]">
          <span data-brand-logo className="block shrink-0"><Logo size={32} id="side" /></span>
          <span className="min-w-0 text-left compact:hidden">
            <span className="block text-[14.5px] font-bold leading-tight tracking-[-0.015em]">TRM-Craft</span>
            <span className="block text-[11.5px] leading-tight text-muted">Version <span className="font-mono">{appVersion(version)}</span></span>
          </span>
        </button>
      </div>
      <div className="px-3 pb-1 compact:px-2.5">
        <button onClick={() => setPalette(true)} title={`${t('dash.search')} (${t('side.key')} K)`} aria-label={t('dash.search')} data-search className="press no-drag flex h-9 w-full items-center gap-2.5 rounded-[11px] bg-line/[0.06] px-3 text-[13px] text-muted hover:bg-line/[0.09] hover:text-dim compact:h-11 compact:justify-center compact:px-0">
          <Search size={16} strokeWidth={1.9} className="shrink-0" /><span className="flex-1 text-left compact:hidden">{t('dash.search')}</span><kbd className="font-sans text-[11.5px] text-quiet compact:hidden">{t('side.key')} K</kbd>
        </button>
      </div>
      <div ref={list} data-nav-scroll className="no-bar relative flex min-h-0 flex-1 flex-col gap-0.5 overflow-y-auto overflow-x-hidden px-3 pb-3 compact:items-center compact:px-0">
        <ActivePill host={list} active={active} className="rounded-[11px] bg-accent/[0.13] shadow-[inset_0_1px_0_rgb(255_255_255/0.05)]" />
        <h2 className="px-3 pb-1 pt-3 text-[11.5px] font-semibold text-quiet compact:sr-only">{t('side.overview')}</h2>
        {items.map((it) => <NavButton key={it.id} it={it} active={page === it.id} count={it.id === 'problems' ? problems : 0} dot={it.id === 'updates' && hasUpdate} onGo={go} />)}
        {ids.length > 0 && <h2 className="px-3 pb-1 pt-4 text-[11.5px] font-semibold text-quiet compact:sr-only">{t('nav.server')}</h2>}
        {ids.length > 0 && <div className="my-1.5 hidden h-px w-7 shrink-0 bg-line/10 compact:block" aria-hidden />}
        {ids.map((id) => <ServerButton key={id} id={id} />)}
      </div>
      <div className="shrink-0 border-t border-line/[0.05] px-3 py-2.5 compact:px-2.5"><div className={clsx('rounded-[11px]', page === 'settings' && 'bg-accent/[0.13]')}><NavButton it={settingsItem} active={page === 'settings'} onGo={go} /></div></div>
    </nav>
  )
})
