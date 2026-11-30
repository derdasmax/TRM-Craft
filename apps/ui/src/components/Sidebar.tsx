import { AnimatePresence, motion } from 'framer-motion'
import { Archive, Cpu, Download, Globe, LayoutDashboard, Package, Server, Settings, SquareTerminal, Users } from 'lucide-react'
import clsx from 'clsx'
import { useStore, type Page, type ServerTab } from '../lib/store'
import { useT, type Key } from '../lib/i18n'
import { Counter } from './Counter'

type Item = { id: string; icon: typeof Settings; label: Key; page: Page; tab?: ServerTab }

const items: Item[] = [
  { id: 'dashboard', icon: LayoutDashboard, label: 'nav.dashboard', page: 'dashboard' },
  { id: 'server', icon: Server, label: 'nav.server', page: 'server', tab: 'settings' },
  { id: 'mods', icon: Package, label: 'nav.mods', page: 'server', tab: 'mods' },
  { id: 'players', icon: Users, label: 'nav.players', page: 'server', tab: 'players' },
  { id: 'console', icon: SquareTerminal, label: 'nav.console', page: 'server', tab: 'console' },
  { id: 'backups', icon: Archive, label: 'nav.backups', page: 'server', tab: 'backups' },
  { id: 'network', icon: Globe, label: 'nav.network', page: 'server', tab: 'network' },
  { id: 'updates', icon: Download, label: 'nav.updates', page: 'updates' },
]

/** Fortschrittsbalken der PC-Auslastung unten in der Seitenleiste. */
function Usage() {
  const t = useT()
  const u = useStore((s) => s.usage)
  if (!u) return null
  const ramPct = Math.round((u.ramUsedMb / u.ramTotalMb) * 100)
  const tone = (v: number) => (v >= 90 ? 'bg-danger' : v >= 75 ? 'bg-warn' : 'bg-accent')
  const Bar = ({ v }: { v: number }) => (
    <div className="mt-1.5 h-1 overflow-hidden rounded-full bg-line/10"><motion.div className={clsx('h-full rounded-full', tone(v))} animate={{ width: `${v}%` }} transition={{ duration: 0.6, ease: [0.23, 1, 0.32, 1] }} /></div>
  )
  return (
    <div className="hairline mx-3 mb-2 hidden rounded-card bg-surface/70 p-3 lg:block" role="status" aria-label={`CPU ${u.cpu}%, RAM ${ramPct}%`}>
      <div className="mb-2 flex items-center gap-1.5 text-[11.5px] text-muted"><Cpu size={12} strokeWidth={1.75} />{t('side.usage')}</div>
      <div className="flex items-baseline justify-between text-[12px]"><span className="font-medium">CPU</span><span className="font-mono tabular-nums"><Counter value={u.cpu} /> %</span></div>
      <Bar v={u.cpu} />
      <div className="mt-2.5 flex items-baseline justify-between text-[12px]"><span className="font-medium">RAM</span><span className="font-mono tabular-nums"><Counter value={u.ramUsedMb / 1024} decimals={1} /> / {(u.ramTotalMb / 1024).toFixed(0)} GB</span></div>
      <Bar v={ramPct} />
    </div>
  )
}

export function Sidebar() {
  const page = useStore((s) => s.page)
  const tab = useStore((s) => s.serverTab)
  const setPage = useStore((s) => s.setPage)
  const navTab = useStore((s) => s.navTab)
  const updater = useStore((s) => s.updater)
  const hasUpdate = updater?.phase === 'available' || updater?.phase === 'downloading' || updater?.phase === 'ready'
  const t = useT()
  const go = (it: Item) => (it.tab ? navTab(it.tab) : setPage(it.page))
  const isActive = (it: Item) => (it.tab ? page === 'server' && tab === it.tab : page === it.page)
  const settings: Item = { id: 'settings', icon: Settings, label: 'nav.settings', page: 'settings' }
  const Btn = ({ it }: { it: Item }) => {
    const active = isActive(it)
    return (
      <button
        onClick={() => go(it)}
        aria-current={active ? 'page' : undefined}
        title={t(it.label)}
        className={clsx('group relative flex h-10 w-10 items-center gap-3 rounded-ctl px-[11px] text-[13.5px] transition-colors duration-150 lg:w-auto', active ? 'text-accent' : 'text-dim hover:text-fg')}
      >
        {active && <motion.span layoutId="nav-pill" className="absolute inset-0 rounded-ctl bg-accent/10" transition={{ type: 'spring', duration: 0.35, bounce: 0.1 }} />}
        <it.icon size={18} strokeWidth={1.75} className="relative shrink-0 transition-transform duration-150 group-hover:scale-110" />
        <span className="relative hidden lg:inline">{t(it.label)}</span>
        {it.id === 'updates' && hasUpdate && <span className="pulse-dot absolute right-2 top-2 h-2 w-2 rounded-full bg-accent lg:left-auto lg:right-3 lg:top-3.5" aria-label={t('upd.new')} />}
      </button>
    )
  }
  return (
    <nav className="flex w-[60px] shrink-0 flex-col items-center border-r border-line/[0.06] bg-side py-3 lg:w-[220px] lg:items-stretch" aria-label="Navigation">
      <div className="flex flex-1 flex-col items-center gap-1 lg:items-stretch lg:px-3">
        {items.map((it) => <Btn key={it.id} it={it} />)}
      </div>
      <AnimatePresence>{<Usage key="usage" />}</AnimatePresence>
      <div className="flex flex-col items-center lg:items-stretch lg:px-3"><Btn it={settings} /></div>
    </nav>
  )
}
