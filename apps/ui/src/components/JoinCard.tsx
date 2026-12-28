import { Copy, QrCode as QrIcon } from 'lucide-react'
import { useCallback, useRef, useState } from 'react'
import clsx from 'clsx'
import { copyText } from '../lib/clipboard'
import { invoke } from '../lib/bridge'
import { useLoad } from '../lib/load'
import { useT } from '../lib/i18n'
import { useStore } from '../lib/store'
import { QrCode } from './QrCode'
import { Button, Popover } from './ui'

/** Beitritts-Adresse eines Servers mit Kopieren und QR-Code. */
export function JoinCard({ id, className }: { id: string; className?: string }) {
  const t = useT()
  const notify = useStore((s) => s.notify)
  const status = useStore((s) => s.servers[id]?.status)
  const tunnel = useStore((s) => s.tunnel.status)
  const q = useLoad(() => invoke('net.join', id), [id, status, tunnel], 'Adresse laden')
  const [qr, setQr] = useState(false)
  const anchor = useRef<HTMLDivElement>(null)
  const close = useCallback(() => setQr(false), [])
  const join = q.data ?? {}
  const main = join.java?.address ?? (join.bedrock ? `${join.bedrock.address}:${join.bedrock.port}` : '')
  const copy = () => { copyText(main).then(() => notify(t('net.copied')), () => notify(t('net.copyFailed'))) }
  return (
    <div className={clsx('card flex h-full flex-col px-5 py-4', className)} data-join>
      <div className="t-label">{t('dash.join')}</div>
      {main
        ? <div className="mt-1.5 select-text break-all font-mono text-[18px] font-semibold leading-snug tracking-[-0.02em]" data-nodrag>{main}</div>
        : <p className="mt-1.5 text-[13px] text-muted">{q.status === 'loading' ? '…' : t('net.join.none')}</p>}
      {join.bedrock && join.java && <p className="mt-1 text-[12.5px] text-muted">Bedrock: {join.bedrock.address === join.java.address ? t('dash.join.same') : join.bedrock.address}, Port {join.bedrock.port}</p>}
      <div ref={anchor} className="mt-auto flex flex-wrap gap-2 pt-4">
        <Button className="flex-1" disabled={!main} onClick={copy}><Copy size={14} strokeWidth={2} />{t('net.copy')}</Button>
        <Button className="flex-1" variant="ghost" disabled={!main} aria-expanded={qr} onClick={() => setQr((v) => !v)}><QrIcon size={14} strokeWidth={2} />{t('dash.join.qr')}</Button>
      </div>
      <Popover open={qr && !!main} onClose={close} anchor={anchor} label={t('dash.join.qr')} width={236} className="p-4 text-center"><div className="grid place-items-center"><QrCode text={main} size={184} /></div><p className="mt-3 break-all font-mono text-[12px] text-muted">{main}</p></Popover>
    </div>
  )
}
