import { NetworkGlobal } from '../components/NetworkGlobal'
import { NetworkTab } from '../components/NetworkTab'
import { ServerPicker, usePickedServer } from '../components/ServerPicker'
import { PageHead } from '../components/ui'
import { useT } from '../lib/i18n'

/** Netzwerk für den gewählten Server. Ohne Server gibt es Adressen und den Tunnel. */
export function NetworkPage() {
  const t = useT()
  const { server, list } = usePickedServer()
  if (!server) return <NetworkGlobal />
  return (
    <div className="page-pad mx-auto max-w-[1180px]">
      <PageHead title={t('nav.network')} sub={t('net.sub', { n: server.name })}><ServerPicker value={server.id} list={list} /></PageHead>
      <NetworkTab key={server.id} server={server} />
    </div>
  )
}
