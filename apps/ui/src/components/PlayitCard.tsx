import { Copy, ExternalLink, RotateCw, ShieldAlert } from 'lucide-react'
import { copyText } from '../lib/clipboard'
import clsx from 'clsx'
import type { ServerView, TunnelEntry } from '@trm/core'
import { Button, Switch } from './ui'
import { act } from '../lib/act'
import { invoke } from '../lib/bridge'
import { useStore } from '../lib/store'

const PREMIUM_URL = 'https://playit.gg/support/playit-premium/'

function copy(text: string, what = 'Kopiert.') {
  void copyText(text).then(() => useStore.getState().notify(what), () => useStore.getState().notify('Kopieren nicht möglich.'))
}

/** Eine Zeile pro Tunnel: Zustand und, wenn fertig, die Adresse zum Kopieren. */
export function TunnelLine({ e, label }: { e: TunnelEntry; label: string }) {
  return (
    <div className="flex flex-wrap items-center gap-2 rounded-ctl bg-black/30 px-3 py-2 text-[13px]" data-tunnel={e.key} data-tunnel-state={e.status}>
      <span className="font-medium">{label}</span>
      {e.status === 'ok' && e.address ? (
        <>
          <span className="select-text font-mono text-[14px] text-accent">{e.address}</span>
          <button aria-label={`${label}: Adresse kopieren`} onClick={() => copy(e.address!, 'Adresse kopiert.')} className="no-drag grid h-7 w-7 place-items-center rounded-ctl text-muted hover:text-fg"><Copy size={13} /></button>
        </>
      ) : e.status === 'pending' ? <span className="text-muted">wird angelegt …</span>
        : <span className={e.status === 'needs-premium' ? 'text-warn' : 'text-danger'}>{e.status === 'needs-premium' ? 'braucht Premium' : 'Fehler'}</span>}
    </div>
  )
}

/** Gemeinsamer Zustand des Agenten: lädt, wartet auf die Bestätigung im Browser, verbunden, Fehler. */
export function AgentStatus({ compact }: { compact?: boolean }) {
  const t = useStore((s) => s.tunnel)
  const text = t.status === 'downloading' ? 'playit-Agent wird geladen und geprüft …'
    : t.status === 'starting' ? (t.claimUrl ? 'Warte darauf, dass du den Agenten im Browser bestätigst.' : 'Agent startet …')
      : t.status === 'running' ? 'Agent verbunden' : t.status === 'error' ? 'Fehler beim Agenten' : 'Agent aus'
  return (
    <div className="space-y-2" data-agent={t.status}>
      <div className="flex flex-wrap items-center gap-2 text-[13px]">
        <span className={clsx('rounded-full px-2.5 py-0.5 text-[11.5px]', t.status === 'running' ? 'border border-[#23402F] bg-[#121C16] text-accent' : t.status === 'error' ? 'bg-danger/15 text-danger' : 'bg-raised text-muted')}>{text}</span>
        {t.claimUrl && t.status !== 'running' && (
          <>
            <Button onClick={() => void invoke('shell.openExternal', t.claimUrl!)}><ExternalLink size={14} />Im Browser bestätigen</Button>
            <Button variant="ghost" onClick={() => copy(t.claimUrl!, 'Link kopiert.')}><Copy size={14} />Link kopieren</Button>
          </>
        )}
        {(t.restarts ?? 0) > 0 && !compact && <span className="text-[12px] text-muted">{t.restarts}× automatisch neu gestartet</span>}
      </div>
      {t.error && <p className="text-[12.5px] text-danger">{t.error}</p>}
    </div>
  )
}

/** Meldung bei fehlendem Premium: ehrlich, mit Weg zum Buchen und mit der kostenlosen Alternative. */
export function PremiumNote({ message }: { message: string }) {
  return (
    <div className="flex gap-3 rounded-card bg-warn/10 p-3 text-[12.5px]" role="alert" data-state="premium">
      <ShieldAlert size={18} className="mt-0.5 shrink-0 text-warn" strokeWidth={1.75} />
      <div className="min-w-0 flex-1">
        <p>{message}</p>
        <div className="mt-2 flex flex-wrap gap-2">
          <Button variant="ghost" onClick={() => void invoke('shell.openExternal', PREMIUM_URL)}><ExternalLink size={14} />playit Premium ansehen</Button>
          <Button variant="ghost" onClick={() => void act(() => invoke('net.tunnel.retry'))}><RotateCw size={14} />Erneut versuchen</Button>
        </div>
      </div>
    </div>
  )
}

/** Im Reiter „Netzwerk“: Java- und Bedrock-Tunnel für diesen Server an- und ausschalten. */
export function PlayitServerTunnels({ server }: { server: ServerView }) {
  const cfg = useStore((s) => s.settings.playit.servers[server.id]) ?? { java: false, bedrock: false }
  const entries = useStore((s) => s.tunnel.tunnels) ?? []
  const set = (patch: Partial<{ java: boolean; bedrock: boolean }>) => void act(() => invoke('net.tunnel.server', { id: server.id, java: cfg.java, bedrock: cfg.bedrock, ...patch }))
  const java = entries.find((e) => e.key === `java:${server.id}`)
  const bedrock = entries.find((e) => e.key === `bedrock:${server.id}`)
  const canBedrock = server.edition === 'bedrock' || !!server.bedrockPort
  return (
    <div className="mt-4 space-y-3 border-t border-line/[0.08] pt-4" data-playit="server">
      <div className="text-[13px] font-medium">Freunde ohne Portfreigabe joinen lassen</div>
      <p className="text-[12.5px] text-muted">TRM-Craft legt dafür bei playit.gg einen Tunnel für diesen Server an. Die Adresse steht danach hier und in der Join-Karte auf dem Dashboard.</p>
      {server.edition === 'java' && (
        <div className="space-y-2">
          <div className="flex items-center justify-between gap-3 text-[13px]"><span>Java-Tunnel (TCP {server.port})</span><Switch label="Java-Tunnel" checked={cfg.java} onChange={(java) => set({ java })} /></div>
          {cfg.java && java && <TunnelLine e={java} label="Java" />}
          {cfg.java && java?.status === 'needs-premium' && <PremiumNote message={java.message ?? ''} />}
        </div>
      )}
      {canBedrock && (
        <div className="space-y-2">
          <div className="flex items-center justify-between gap-3 text-[13px]"><span>Bedrock-Tunnel (UDP {server.edition === 'bedrock' ? server.port : (server.bedrockPort ?? 19132)})</span><Switch label="Bedrock-Tunnel" checked={cfg.bedrock} onChange={(bedrock) => set({ bedrock })} /></div>
          {cfg.bedrock && bedrock && <TunnelLine e={bedrock} label="Bedrock" />}
          {cfg.bedrock && bedrock?.status === 'needs-premium' && <PremiumNote message={bedrock.message ?? ''} />}
        </div>
      )}
    </div>
  )
}
