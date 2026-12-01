import { AnimatePresence } from 'framer-motion'
import { BookOpen, Copy, Globe, Network, Radar, ShieldCheck, Waypoints } from 'lucide-react'
import { useCallback, useEffect, useState } from 'react'
import clsx from 'clsx'
import type { DomainConfig, FirewallStatus, JoinInfo, NetInfo, ReachResult, ServerView, UpnpStatus } from '@trm/core'
import { PortGuide } from './PortGuide'
import { QrCode } from './QrCode'
import { Button, Switch } from './ui'
import { act } from '../lib/act'
import { invoke } from '../lib/bridge'
import { useT, type Key } from '../lib/i18n'
import { useStore } from '../lib/store'
import { LoadState } from './LoadState'
import { useLoad } from '../lib/load'

const field = 'no-drag hairline h-9 select-text rounded-ctl bg-raised/60 px-3 text-[13px] outline-none focus:border-accent/50'
export const Card = ({ icon: I, title, children, className }: { icon: typeof Globe; title: string; children: React.ReactNode; className?: string }) => (
  <section className={clsx('hairline rounded-card bg-surface p-5', className)}><h3 className="mb-3 flex items-center gap-2 font-display text-[15px] font-semibold"><I size={16} strokeWidth={1.75} className="text-accent" />{title}</h3>{children}</section>
)

function Addr({ label, address, port, note, copyLabel, udpLabel, portLabel, onCopy }: { label: string; address: string; port?: number; note?: string; copyLabel: string; udpLabel: string; portLabel: string; onCopy: (text: string) => void }) {
  return (
    <div className="flex items-center gap-3 rounded-ctl bg-raised/50 px-4 py-3">
      <div className="min-w-0 flex-1"><div className="text-[12px] text-muted">{label}</div><div className="select-text truncate font-mono text-[15px]">{address}{port ? <span className="text-muted"> · {portLabel} {port} {udpLabel}</span> : null}</div>{note && <div className="text-[12px] text-muted">{note}</div>}</div>
      <Button variant="ghost" aria-label={copyLabel} onClick={() => onCopy(port ? `${address}:${port}` : address)}><Copy size={14} />{copyLabel}</Button>
    </div>
  )
}

export function Tile({ label, children, ok }: { label: string; children: React.ReactNode; ok?: boolean }) {
  return (
    <div className={clsx('rounded-card border p-4', ok ? 'border-[#23402F] bg-gradient-to-b from-[#121C16] to-surface' : 'border-line/[0.075] bg-surface')}>
      <div className="text-[12px] text-muted">{label}</div>
      <div className={clsx('mt-1.5 select-text truncate font-mono text-[19px] font-medium', ok && 'text-accent')}>{children}</div>
    </div>
  )
}

export function NetworkTab({ server }: { server: ServerView }) {
  const t = useT()
  const notify = useStore((s) => s.notify)
  const tunnel = useStore((s) => s.tunnel)
  const [info, setInfo] = useState<NetInfo | null>(null)
  const [join, setJoin] = useState<JoinInfo>({})
  const [domain, setDomain] = useState<DomainConfig | null>(null)
  const [upnp, setUpnp] = useState<UpnpStatus | null>(null)
  const [fw, setFw] = useState<FirewallStatus | null>(null)
  const [reach, setReach] = useState<ReachResult[] | null>(null)
  const [guide, setGuide] = useState(false)
  const [busy, setBusy] = useState<string | null>(null)
  const [dom, setDom] = useState({ domain: '', sub: 'play', srv: true })
  const [hasToken, setHasToken] = useState(false)
  const [token, setToken] = useState('')

  const [boot, setBoot] = useState<{ status: 'loading' | 'ready' | 'error'; error?: string }>({ status: 'loading' })
  const loadAll = useCallback(async () => {
    // Alles gleichzeitig, jeder Aufruf mit Zeitlimit. Ohne die Netzwerk-Infos zeigt der Reiter einen Fehler mit „Erneut versuchen“.
    const [i, j, d, f, tk] = await Promise.allSettled([invoke('net.info'), invoke('net.join', server.id), invoke('net.domain.get', server.id), invoke('net.firewall.status', server.id), invoke('secrets.has', 'cloudflare')])
    if (i.status === 'rejected') { setBoot({ status: 'error', error: i.reason instanceof Error ? i.reason.message : String(i.reason) }); return }
    setInfo(i.value)
    setJoin(j.status === 'fulfilled' ? j.value : {})
    setDomain(d.status === 'fulfilled' ? d.value : null)
    setFw(f.status === 'fulfilled' ? f.value : null)
    setHasToken(tk.status === 'fulfilled' ? tk.value : false)
    setBoot({ status: 'ready' })
  }, [server.id])
  useEffect(() => { setBoot({ status: 'loading' }); void loadAll() }, [loadAll])
  const bootQ = { status: boot.status, data: undefined, error: boot.error, reload: () => { setBoot({ status: 'loading' }); void loadAll() } }
  useEffect(() => { invoke('net.upnp.status').then(setUpnp).catch(() => setUpnp({ available: false, mapped: [] })) }, [])

  const run = async (key: string, fn: () => Promise<unknown>, done?: string) => {
    setBusy(key)
    const ok = await act(async () => { await fn(); return true })
    setBusy(null)
    if (ok && done) notify(done)
    void loadAll()
    return ok
  }
  const copy = (text: string) => { void navigator.clipboard.writeText(text); notify(t('net.copied')) }
  const ports = [{ port: server.port, protocol: server.edition === 'bedrock' ? 'UDP' : 'TCP' }, ...(server.bedrockPort ? [{ port: server.bedrockPort, protocol: 'UDP' }] : [])]
  const qrText = join.java?.address ?? (join.bedrock ? `${join.bedrock.address}:${join.bedrock.port}` : '')
  const mine = upnp?.mapped.some((m) => m.port === server.port)

  const reachOk = reach?.some((r) => r.online)
  if (boot.status !== 'ready') return <LoadState q={bootQ} />
  return (
    <div className="grid gap-4 lg:grid-cols-3">
      <div className="grid gap-4 sm:grid-cols-3 lg:col-span-3">
        <Tile label={t('net.public')}>{info?.publicIp ?? t('net.unknown')}</Tile>
        <Tile label={t('net.local')}>{info?.localIps[0] ?? t('net.unknown')}</Tile>
        <Tile label={t('net.reach')} ok={!!reachOk}>{reach === null ? t('net.reach.unchecked') : reachOk ? t('net.reach.yes') : t('net.reach.no')}</Tile>
      </div>
      <div className="lg:col-span-3"><Card icon={Globe} title={t('net.join')}>
        {!join.java && !join.bedrock ? <p className="text-[13px] text-muted">{t('net.join.none')}</p> : (
          <div className="flex flex-wrap items-start gap-4">
            <div className="min-w-[260px] flex-1 space-y-2.5">
              {join.java && <Addr label={t('net.join.java')} address={join.java.address} note={join.java.note ?? (domain?.srv ? t('net.join.note.srv') : undefined)} copyLabel={t('net.copy')} udpLabel={t('net.join.udp')} portLabel={t('net.join.port')} onCopy={copy} />}
              {join.bedrock && <Addr label={t('net.join.bedrock')} address={join.bedrock.address} port={join.bedrock.port} note={server.edition === 'java' ? t('net.join.note.bedrock') : undefined} copyLabel={t('net.copy')} udpLabel={t('net.join.udp')} portLabel={t('net.join.port')} onCopy={copy} />}
            </div>
            {qrText && <QrCode text={qrText} />}
          </div>
        )}
        <div className="mt-3 flex flex-wrap gap-x-6 gap-y-1 font-mono text-[12px] text-muted"><span>{t('net.public')}: {info?.publicIp ?? t('net.unknown')}</span><span>{t('net.local')}: {info?.localIps[0] ?? t('net.unknown')}</span></div>
      </Card></div>

      <Card icon={Network} title={t('net.dom')} className="lg:col-span-2 lg:row-span-2">
        {!hasToken ? (
          <div className="space-y-2"><p className="text-[12.5px] text-muted">{t('net.dom.token.hint')}</p>
            <div className="flex gap-2"><input type="password" autoComplete="off" value={token} onChange={(e) => setToken(e.target.value)} aria-label={t('net.dom.token')} placeholder={t('net.dom.token')} className={clsx(field, 'flex-1 font-mono')} />
              <Button disabled={!token.trim()} onClick={async () => { if (await act(async () => { await invoke('secrets.set', { name: 'cloudflare', value: token }); return true })) { setToken(''); setHasToken(true) } }}>{t('int.save')}</Button></div></div>
        ) : domain ? (
          <div className="space-y-3"><p className="text-[13px]">{t('net.dom.active', { h: domain.host, ip: domain.lastIp ?? '?' })}</p><p className="text-[12px] text-muted">{t('net.dom.ddns')}</p><Button variant="ghost" disabled={!!busy} onClick={() => run('dr', () => invoke('net.domain.remove', server.id))}>{t('net.dom.remove')}</Button></div>
        ) : (
          <div className="space-y-3">
            <div className="grid grid-cols-[1fr_auto] gap-2"><input value={dom.domain} onChange={(e) => setDom({ ...dom, domain: e.target.value })} placeholder="meinname.net" aria-label={t('net.dom.domain')} className={field} /><input value={dom.sub} onChange={(e) => setDom({ ...dom, sub: e.target.value })} placeholder="play" aria-label={t('net.dom.sub')} className={clsx(field, 'w-28')} /></div>
            {server.edition === 'java' && <label className="flex items-center justify-between gap-3 text-[13px]">{t('net.dom.srv')}<Switch label={t('net.dom.srv')} checked={dom.srv} onChange={(srv) => setDom({ ...dom, srv })} /></label>}
            <div className="flex gap-2"><Button disabled={!!busy || !dom.domain.trim()} onClick={() => run('ds', () => invoke('net.domain.set', { id: server.id, domain: dom.domain, sub: dom.sub, srv: server.edition === 'java' && dom.srv }), t('net.dom.done'))}>{t('net.dom.setup')}</Button>
              <Button variant="ghost" onClick={async () => { const r = await invoke('net.cf.verify'); notify(r.ok ? t('net.dom.verified') : (r.message ?? '')) }}>{t('net.dom.verify')}</Button></div>
          </div>
        )}
      </Card>

      <Card icon={Radar} title={t('net.reach')}>
        <div className="flex items-center gap-3"><Button disabled={busy === 'reach' || server.status !== 'running'} onClick={async () => { setBusy('reach'); const r = await act(() => invoke('net.reach', server.id)); setBusy(null); if (r) setReach(r) }}>{t('net.reach.check')}</Button></div>
        <p className="mt-2 text-[12px] text-muted">{t('net.reach.privacy')}</p>
        {reach?.map((r) => <div key={r.address} role="status" className={clsx('mt-3 rounded-ctl px-3 py-2 text-[13px]', r.online ? 'bg-accent/10 text-accent' : 'bg-danger/10')}><span className="font-mono">{r.address}</span>: {r.online ? t('net.reach.ok') : r.hint}</div>)}
      </Card>

      <Card icon={Waypoints} title={t('net.upnp')}>
        <p className="mb-3 text-[13px] text-muted">{upnp === null ? '…' : upnp.available ? t('net.upnp.found') : t('net.upnp.none')}</p>
        <div className="flex flex-wrap gap-2">
          {mine ? <Button variant="ghost" disabled={!!busy} onClick={() => run('uc', async () => { await invoke('net.upnp.close', server.id); setUpnp(await invoke('net.upnp.status')) }, t('net.upnp.closed'))}>{t('net.upnp.close')}</Button>
            : <Button disabled={!!busy || upnp?.available === false} onClick={() => run('uo', async () => { await invoke('net.upnp.open', server.id); setUpnp(await invoke('net.upnp.status')) }, t('net.upnp.opened'))}>{t('net.upnp.open')}</Button>}
          <Button variant="ghost" onClick={() => setGuide(true)}><BookOpen size={14} />{t('net.guide')}</Button>
        </div>
        <ul className="mt-3 font-mono text-[12px] text-muted">{ports.map((p) => <li key={p.port}>{p.protocol} {p.port}</li>)}</ul>
      </Card>

      <Card icon={ShieldCheck} title={t('net.fw')}>
        {fw && !fw.supported ? <p className="text-[13px] text-muted">{t('net.fw.unsupported')}</p> : <>
          <ul className="mb-3 space-y-1 font-mono text-[12.5px]">{fw?.rules.map((r) => <li key={`${r.protocol}${r.port}`} className="flex justify-between"><span>{r.protocol} {r.port}</span><span className={r.present ? 'text-accent' : 'text-warn'}>{r.present ? t('net.fw.present') : t('net.fw.missing')}</span></li>)}</ul>
          <div className="flex flex-wrap gap-2"><Button disabled={!!busy} onClick={() => run('fa', () => invoke('net.firewall.add', server.id), t('net.fw.done'))}>{t('net.fw.add')}</Button><Button variant="ghost" disabled={!!busy} onClick={() => run('fr', () => invoke('net.firewall.remove', server.id), t('net.fw.done'))}>{t('net.fw.remove')}</Button></div>
          <p className="mt-2 text-[12px] text-muted">{t('net.fw.admin')}</p></>}
      </Card>

      <Card icon={Waypoints} title={t('net.tun')} className="lg:col-span-3">
        <p className="mb-3 text-[12.5px] text-muted">{t('net.tun.hint')}</p>
        <div className="flex flex-wrap items-center gap-2">
          {tunnel.status === 'stopped' || tunnel.status === 'error' ? <Button onClick={() => act(() => invoke('net.tunnel.start'))}>{t('net.tun.start')}</Button> : <Button variant="ghost" onClick={() => act(() => invoke('net.tunnel.stop'))}>{t('net.tun.stop')}</Button>}
          <span className="text-[12.5px] text-muted">{t(`net.tun.status.${tunnel.status}` as Key)}</span>
          {tunnel.claimUrl && <Button variant="ghost" onClick={() => invoke('shell.openExternal', tunnel.claimUrl!)}>{t('net.tun.claim')}</Button>}
        </div>
        {tunnel.error && <p className="mt-2 text-[12.5px] text-danger">{tunnel.error}</p>}
        {tunnel.status === 'running' && (tunnel.addresses?.length
          ? <div className="mt-3 space-y-2"><p className="text-[12.5px] text-muted">Mit dieser Adresse treten deine Mitspieler bei:</p>
              {tunnel.addresses.map((a) => <div key={a.address} className="flex flex-wrap items-center gap-2 rounded-ctl bg-black/30 px-3 py-2"><span className="select-text font-mono text-[14px] text-accent">{a.address}</span><span className="text-[12px] text-muted">{a.name ?? ''} {a.proto.toUpperCase()}</span><Button variant="ghost" onClick={() => { void navigator.clipboard.writeText(a.address) }}>Kopieren</Button></div>)}</div>
          : <p className="mt-3 text-[12.5px] text-warn">Noch kein Tunnel angelegt. Öffne playit.gg → Tunnels → „Add Tunnel“ → Minecraft Java, Port {server.port}. Die Adresse erscheint danach hier.</p>)}
        {tunnel.lines.length > 0 && <pre className="mt-3 max-h-32 select-text overflow-auto rounded-ctl bg-black/40 p-3 font-mono text-[11.5px] leading-relaxed text-muted">{tunnel.lines.slice(-8).join('\n')}</pre>}
      </Card>

      <AnimatePresence>{guide && <PortGuide ports={ports} localIp={info?.localIps[0] ?? '192.168.x.x'} onClose={() => setGuide(false)} />}</AnimatePresence>
    </div>
  )
}

