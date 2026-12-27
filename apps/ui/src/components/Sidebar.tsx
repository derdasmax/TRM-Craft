import { motion } from 'framer-motion'
import { Archive, Cpu, Download, ShieldCheck, Stethoscope, TriangleAlert, Globe, LayoutDashboard, Package, Server, Settings, SquareTerminal, Users } from 'lucide-react'
import { Fragment, memo, useCallback } from 'react'
import clsx from 'clsx'
import { useStore, type Page, type ServerTab } from '../lib/store'
import { useT, type Key } from '../lib/i18n'
import { useRenderCount } from '../lib/renderDebug'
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
  { id: 'problems', icon: TriangleAlert, label: 'nav.problems', page: 'problems' },
  { id: 'security', icon: ShieldCheck, label: 'nav.security', page: 'security' },
  { id: 'diagnose', icon: Stethoscope, label: 'nav.diagnose', page: 'diagnose' },
  { id: 'updates', icon: Download, label: 'nav.updates', page: 'updates' },
]
const settingsItem: Item = { id: 'settings', icon: Settings, label: 'nav.settings', page: 'settings' }

/** Überschriften der Gruppen in der Seitenleiste: erscheinen vor dem jeweiligen Eintrag. */
const GROUPS: Record<string, Key> = { server: 'nav.server', problems: 'side.tools' }

const barTone = (v: number) => (v >= 90 ? 'bg-danger' : v >= 75 ? 'bg-warn' : 'bg-accent')

/** Balken mit weicher Breitenänderung. Steht auf oberster Ebene, damit er bei Updates nie neu aufgebaut wird. */
function Bar({ v }: { v: number }) {
  return (
    <div className="mt-1.5 h-1 overflow-hidden rounded-full bg-line/10">
      <div className={clsx('h-full origin-left rounded-full transition-[width,background-color] duration-500 ease-out', barTone(v))} style={{ width: `${v}%` }} />
    </div>
  )
}

/** PC-Auslastung unten in der Seitenleiste. Hört als Einziges auf `usage`. */
const Usage = memo(function Usage() {
  useRenderCount('Sidebar.Usage')
  const t = useT()
  const cpu = useStore((s) => (s.usage ? s.usage.cpu : null))
  const ramUsed = useStore((s) => (s.usage ? s.usage.ramUsedMb : null))
  const ramTotal = useStore((s) => (s.usage ? s.usage.ramTotalMb : null))
  if (cpu === null || ramUsed === null || ramTotal === null) return null
  const ramPct = Math.round((ramUsed / ramTotal) * 100)
  return (
    <div className="side-usage hairline mx-3 mb-2 hidden shrink-0 rounded-card bg-surface/70 p-3 lg:block" role="status" aria-label={`CPU ${cpu}%, RAM ${ramPct}%`}>
      <div className="mb-2 flex items-center gap-1.5 text-[11.5px] text-muted"><Cpu size={12} strokeWidth={1.75} />{t('side.usage')}</div>
      <div className="flex items-baseline justify-between text-[12px]"><span className="font-medium">CPU</span><span className="font-mono tabular-nums"><Counter value={cpu} /> %</span></div>
      <Bar v={cpu} />
      <div className="mt-2.5 flex items-baseline justify-between text-[12px]"><span className="font-medium">RAM</span><span className="font-mono tabular-nums"><Counter value={ramUsed / 1024} decimals={1} /> / {(ramTotal / 1024).toFixed(0)} GB</span></div>
      <Bar v={ramPct} />
    </div>
  )
})

/** Ein Eintrag. Oberste Ebene und memo: Der grüne Hintergrund (`nav-pill`) wird nur beim Wechsel animiert, nie durch ein Neu-Rendern. */
const NavButton = memo(function NavButton({ it, active, badge, onGo }: { it: Item; active: boolean; badge?: boolean; onGo: (it: Item) => void }) {
  const t = useT()
  return (
    <button
      onClick={() => onGo(it)}
      aria-current={active ? 'page' : undefined}
      data-nav={it.id}
      title={t(it.label)}
      className={clsx('group relative flex h-10 w-10 items-center gap-3 rounded-ctl px-[11px] text-[13.5px] transition-colors duration-150 lg:w-auto', active ? 'text-accent' : 'text-dim hover:text-fg')}
    >
      {active && <motion.span layoutId="nav-pill" className="absolute inset-0 rounded-ctl bg-accent/10" transition={{ type: 'spring', duration: 0.35, bounce: 0.1 }} />}
      <it.icon size={18} strokeWidth={1.75} className="relative shrink-0" />
      <span className="relative hidden lg:inline">{t(it.label)}</span>
      {badge && <span className="absolute right-2 top-2 h-2 w-2 rounded-full bg-accent lg:right-3 lg:top-3.5" aria-hidden />}
    </button>
  )
})

export const Sidebar = memo(function Sidebar() {
  useRenderCount('Sidebar')
  const t = useT()
  const page = useStore((s) => s.page)
  const tab = useStore((s) => s.serverTab)
  const setPage = useStore((s) => s.setPage)
  const navTab = useStore((s) => s.navTab)
  const phase = useStore((s) => s.updater?.phase)
  const openProblems = useStore((s) => Object.values(s.problemCounts).reduce((a, b) => a + b, 0))
  const hasUpdate = phase === 'available' || phase === 'downloading' || phase === 'ready'
  const go = useCallback((it: Item) => (it.tab ? navTab(it.tab) : setPage(it.page)), [navTab, setPage])
  const isActive = (it: Item) => (it.tab ? page === 'server' && tab === it.tab : page === it.page)
  return (
    <nav className="flex h-full min-h-0 w-[60px] shrink-0 flex-col items-center overflow-hidden border-r border-line/[0.06] bg-side py-3 lg:w-[220px] lg:items-stretch" aria-label="Navigation">
      <div data-nav-scroll className="flex min-h-0 flex-1 flex-col items-center gap-1 overflow-y-auto overflow-x-hidden lg:items-stretch lg:px-3">
        <div className="mb-2 hidden items-center gap-2.5 px-2.5 pb-1 pt-1 lg:flex" data-brand><img src="./logo.svg" alt="" width={26} height={26} className="rounded-[7px]" draggable={false} /><span className="font-display text-[15px] font-semibold tracking-tight">TRM-Craft</span></div>
        {items.map((it, i) => (
          <Fragment key={it.id}>
            {GROUPS[it.id] && <div className="nav-group hidden lg:block" data-nav-group>{t(GROUPS[it.id]!)}</div>}
            {GROUPS[it.id] && i > 0 && <div className="my-2 h-px w-6 bg-line/10 lg:hidden" aria-hidden />}
            <NavButton it={it} active={isActive(it)} badge={(it.id === 'updates' && hasUpdate) || (it.id === 'problems' && openProblems > 0)} onGo={go} />
          </Fragment>
        ))}
      </div>
      <Usage />
      <div className="flex shrink-0 flex-col items-center pt-1 lg:items-stretch lg:px-3"><NavButton it={settingsItem} active={isActive(settingsItem)} onGo={go} /></div>
    </nav>
  )
})
