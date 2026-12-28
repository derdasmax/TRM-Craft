import { Archive, ChartColumn, FolderOpen, Globe, Package, Plus, Server, SquareTerminal, Users, type LucideIcon } from 'lucide-react'
import type { ServerTab } from '../lib/store'
import { useStore } from '../lib/store'
import { useT, type Key } from '../lib/i18n'
import { Button, Empty, PageHead } from './ui'

const META: Record<ServerTab, { icon: LucideIcon; title: Key; body: Key }> = {
  overview: { icon: Server, title: 'nav.server', body: 'ns.body.generic' },
  settings: { icon: Server, title: 'nav.server', body: 'ns.body.settings' },
  mods: { icon: Package, title: 'nav.mods', body: 'ns.body.mods' },
  players: { icon: Users, title: 'nav.players', body: 'ns.body.players' },
  console: { icon: SquareTerminal, title: 'nav.console', body: 'ns.body.console' },
  backups: { icon: Archive, title: 'nav.backups', body: 'ns.body.backups' },
  network: { icon: Globe, title: 'nav.network', body: 'ns.body.network' },
  files: { icon: FolderOpen, title: 'tab.files', body: 'ns.body.generic' },
  worlds: { icon: Globe, title: 'tab.worlds', body: 'ns.body.generic' },
  schedules: { icon: Server, title: 'tab.schedules', body: 'ns.body.generic' },
  stats: { icon: ChartColumn, title: 'nav.statistics', body: 'ns.body.generic' },
  configs: { icon: Package, title: 'nav.mods', body: 'ns.body.mods' },
  perf: { icon: Server, title: 'tab.perf', body: 'ns.body.generic' },
}

/** Leerer Zustand für alles, was einen Server braucht, solange noch keiner existiert. */
export function NoServer({ tab }: { tab: ServerTab }) {
  const t = useT()
  const setWizard = useStore((s) => s.setWizard)
  const setPage = useStore((s) => s.setPage)
  const m = META[tab]
  return (
    <div className="page-pad mx-auto max-w-[1080px]" data-empty="server">
      <PageHead title={t(m.title)} />
      <Empty icon={m.icon} title={t('ns.title')} action={<><Button onClick={() => setWizard(true)}><Plus size={15} strokeWidth={2.2} />{t('srv.new')}</Button><Button variant="ghost" onClick={() => setPage('dashboard')}>{t('ns.dashboard')}</Button></>}>{t(m.body)}</Empty>
    </div>
  )
}
