import { Globe, Waypoints } from 'lucide-react'
import { useEffect, useState } from 'react'
import type { NetInfo } from '@trm/core'
import { Card, Tile } from './NetworkTab'
import { Button, PageHead } from './ui'
import { act } from '../lib/act'
import { invoke } from '../lib/bridge'
import { useT, type Key } from '../lib/i18n'
import { useStore } from '../lib/store'

/** Netzwerk-Seite ohne Server: Adressen und Tunnel. Domain, Portfreigabe und Erreichbarkeit gibt es mit dem ersten Server. */
export function NetworkGlobal() {
  const t = useT()
  const tunnel = useStore((s) => s.tunnel)
  const setWizard = useStore((s) => s.setWizard)
  const [info, setInfo] = useState<NetInfo | null>(null)
  useEffect(() => { invoke('net.info').then(setInfo).catch(() => setInfo(null)) }, [])
  return (
    <div className="page-pad mx-auto max-w-[1080px]" data-empty="network">
      <PageHead title={t('nav.network')} sub={t('net.sub.none')} />
      <div className="grid gap-4 c-sm:grid-cols-2">
        <Tile label={t('net.public')}>{info?.publicIp ?? t('net.unknown')}</Tile>
        <Tile label={t('net.local')}>{info?.localIps[0] ?? t('net.unknown')}</Tile>
      </div>
      <div className="mt-4 grid gap-4 c-lg:grid-cols-2">
        <Card icon={Waypoints} title={t('net.tun')}>
          <p className="mb-3 text-[12.5px] text-muted">{t('net.tun.hint')}</p>
          <div className="flex flex-wrap items-center gap-2">
            {tunnel.status === 'stopped' || tunnel.status === 'error' ? <Button onClick={() => act(() => invoke('net.tunnel.start'))}>{t('net.tun.start')}</Button> : <Button variant="ghost" onClick={() => act(() => invoke('net.tunnel.stop'))}>{t('net.tun.stop')}</Button>}
            <span className="text-[12.5px] text-muted">{t(`net.tun.status.${tunnel.status}` as Key)}</span>
          </div>
          {tunnel.error && <p className="mt-2 text-[12.5px] text-danger">{tunnel.error}</p>}
        </Card>
        <Card icon={Globe} title={t('ns.title')}>
          <p className="mb-3 text-[13px] text-muted">{t('ns.body.network')}</p>
          <Button onClick={() => setWizard(true)}>{t('srv.new')}</Button>
        </Card>
      </div>
    </div>
  )
}
