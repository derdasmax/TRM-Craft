import { Package } from 'lucide-react'
import { ModsTab } from '../components/ModsTab'
import { NoServer } from '../components/NoServer'
import { ServerPicker, usePickedServer } from '../components/ServerPicker'
import { Button, Empty, PageHead } from '../components/ui'
import { supportsMods } from '../lib/ext'
import { useT } from '../lib/i18n'
import { useStore } from '../lib/store'

/** Mods und Plugins des gewählten Servers. Angeboten werden nur Server, die welche laden können. */
export function ModsPage() {
  const t = useT()
  const { server, list } = usePickedServer(supportsMods)
  const any = useStore((s) => Object.keys(s.servers).length > 0)
  const setPack = useStore((s) => s.setPack)
  if (!server && !any) return <NoServer tab="mods" />
  return (
    <div className="page-pad mx-auto max-w-[1240px]">
      <PageHead title={t('nav.mods')} sub={server && t('mods.sub', { n: server.name })}>{server && <ServerPicker value={server.id} list={list} />}</PageHead>
      {server ? <ModsTab key={server.id} server={server} /> : <Empty icon={Package} title={t('mods.nosrv')} action={<Button onClick={() => setPack(true)}>{t('pack.open')}</Button>}>{t('mods.nosrv.body')}</Empty>}
    </div>
  )
}
