import { motion } from 'framer-motion'
import { Archive, FolderOpen, Globe, Package, Plus, Server, SquareTerminal, Users } from 'lucide-react'
import type { ServerTab } from '../lib/store'
import { useStore } from '../lib/store'
import { useT, type Key } from '../lib/i18n'
import { Button } from './ui'

const META: Record<ServerTab, { icon: typeof Server; title: Key; body: Key }> = {
  settings: { icon: Server, title: 'nav.server', body: 'ns.body.settings' },
  mods: { icon: Package, title: 'nav.mods', body: 'ns.body.mods' },
  players: { icon: Users, title: 'nav.players', body: 'ns.body.players' },
  console: { icon: SquareTerminal, title: 'nav.console', body: 'ns.body.console' },
  backups: { icon: Archive, title: 'nav.backups', body: 'ns.body.backups' },
  network: { icon: Globe, title: 'nav.network', body: 'ns.body.network' },
  files: { icon: FolderOpen, title: 'tab.files', body: 'ns.body.generic' },
  worlds: { icon: Globe, title: 'tab.worlds', body: 'ns.body.generic' },
  schedules: { icon: Server, title: 'tab.schedules', body: 'ns.body.generic' },
  perf: { icon: Server, title: 'tab.perf', body: 'ns.body.generic' },
}

/** Schöner leerer Zustand für alle Server-Seiten, solange noch kein Server existiert. */
export function NoServer({ tab }: { tab: ServerTab }) {
  const t = useT()
  const setWizard = useStore((s) => s.setWizard)
  const setPage = useStore((s) => s.setPage)
  const m = META[tab]
  const Icon = m.icon
  return (
    <div className="mx-auto max-w-3xl p-8" data-empty="server">
      <h1 className="mb-6 font-display text-[28px] font-semibold tracking-tight">{t(m.title)}</h1>
      <motion.div initial={{ opacity: 0, y: 8 }} animate={{ opacity: 1, y: 0 }} transition={{ duration: 0.25 }} className="pixel-grid hairline grid place-items-center rounded-card px-6 py-16 text-center">
        <div className="max-w-sm">
          <div className="mx-auto mb-4 grid h-12 w-12 place-items-center rounded-ctl bg-accent/10 text-accent"><Icon size={22} strokeWidth={1.5} /></div>
          <h2 className="font-display text-[17px] font-semibold">{t('ns.title')}</h2>
          <p className="mt-2 text-[13px] leading-relaxed text-muted">{t(m.body)}</p>
          <div className="mt-5 flex justify-center gap-2">
            <Button onClick={() => setWizard(true)}><Plus size={15} strokeWidth={2} />{t('srv.new')}</Button>
            <Button variant="ghost" onClick={() => setPage('dashboard')}>{t('ns.dashboard')}</Button>
          </div>
        </div>
      </motion.div>
    </div>
  )
}
