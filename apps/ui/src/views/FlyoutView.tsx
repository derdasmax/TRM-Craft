import { AppWindow, Copy, Download, Play, RotateCw, Send, Square, TriangleAlert } from 'lucide-react'
import { copyText } from '../lib/clipboard'
import { useCallback, useEffect, useMemo, useState } from 'react'
import clsx from 'clsx'
import type { Problem } from '@trm/core'
import { LiveMap } from '../components/LiveMap'
import { invoke } from '../lib/bridge'
import { useStore } from '../lib/store'
import { PopupRoot } from './PopupRoot'

const iconBtn = 'menu-item grid h-7 w-7 place-items-center rounded-[6px] outline-none disabled:opacity-40'

function Join({ id }: { id: string }) {
  const [addr, setAddr] = useState<string | null>(null)
  const [copied, setCopied] = useState(false)
  useEffect(() => { let off = false; invoke('net.join', id).then((j) => { if (!off) setAddr(j.java?.address ?? (j.bedrock ? `${j.bedrock.address}:${j.bedrock.port}` : null)) }).catch(() => {}); return () => { off = true } }, [id])
  if (!addr) return null
  return (
    <div className="mt-2 flex items-center gap-2 rounded-[6px] bg-fg/[0.05] px-2 py-1 text-[12px]">
      <span className="min-w-0 flex-1 select-text truncate font-mono" data-join-address>{addr}</span>
      <button className={iconBtn} aria-label="Join-Adresse kopieren" onClick={() => void copyText(addr).then(() => { setCopied(true); setTimeout(() => setCopied(false), 1200) })}>
        {copied ? <span className="text-[11px] text-accent">✓</span> : <Copy size={14} strokeWidth={1.6} />}
      </button>
    </div>
  )
}

/** Schnellansicht: Server, Join-Adresse, Probleme, Update-Hinweis, kleine Karte und ein Befehlsfeld. */
export function FlyoutView() {
  const serverMap = useStore((s) => s.servers)
  const servers = useMemo(() => Object.values(serverMap), [serverMap])
  const stats = useStore((s) => s.stats)
  const counts = useStore((s) => s.problemCounts)
  const phase = useStore((s) => s.updater?.phase)
  const version = useStore((s) => s.updater?.version)
  const [problems, setProblems] = useState<Problem[]>([])
  const [cmd, setCmd] = useState('')
  const [pick, setPick] = useState('')
  const [feedback, setFeedback] = useState('')
  const running = servers.filter((s) => s.status === 'running')
  const hasUpdate = phase === 'available' || phase === 'downloading' || phase === 'ready'
  const active = useMemo(() => [...running].sort((a, b) => b.players.length - a.players.length)[0], [running])
  const target = running.find((s) => s.id === pick) ?? active

  const loadProblems = useCallback(() => {
    const ids = Object.keys(counts).filter((k) => counts[k]! > 0)
    void Promise.all(ids.map((id) => invoke('problems.list', { serverId: id }).catch(() => [] as Problem[]))).then((all) => setProblems(all.flat().filter((p) => p.status === 'open').slice(0, 3)))
  }, [counts])
  useEffect(() => { loadProblems() }, [loadProblems])

  const act = (a: Parameters<typeof invoke<'tray.action'>>[1] extends infer T ? T : never) => void invoke('tray.action', a as never).catch(() => {})
  const send = async () => {
    const c = cmd.trim()
    if (!c || !target) return
    try { await invoke('servers.command', { id: target.id, command: c.replace(/^\//, '') }); setCmd(''); setFeedback(`Gesendet an ${target.name}`) } catch (e) { setFeedback(e instanceof Error ? e.message : 'Fehlgeschlagen') }
    setTimeout(() => setFeedback(''), 2500)
  }
  return (
    <PopupRoot>
      <div data-flyout className="flex max-h-[664px] flex-col">
        <header className="flex items-center gap-2 border-b border-line/[0.08] px-4 py-3">
          <img src="./logo.svg" alt="" width={22} height={22} className="rounded-[5px]" draggable={false} />
          <h1 className="flex-1 font-display text-[14.5px] font-semibold">TRM-Craft</h1>
          <button className="menu-item flex h-7 items-center gap-1.5 rounded-[6px] px-2 text-[12px] outline-none" onClick={() => act({ action: 'open-app' })} data-flyout-open-app><AppWindow size={14} strokeWidth={1.6} />App öffnen</button>
        </header>
        <div className="min-h-0 flex-1 space-y-3 overflow-y-auto p-3">
          {hasUpdate && (
            <button onClick={() => act({ action: 'check-updates' })} data-flyout-update className="menu-item flex w-full items-center gap-2 rounded-[8px] bg-accent/10 px-3 py-2 text-left text-[12.5px] text-accent outline-none">
              <Download size={15} strokeWidth={1.7} /><span className="flex-1">Update {version ?? ''} verfügbar</span>
            </button>
          )}
          {problems.length > 0 && (
            <section data-flyout-problems className="rounded-[8px] bg-warn/10 p-2.5">
              {problems.map((p) => (
                <button key={p.key + p.serverId} onClick={() => act({ action: 'open-server', id: p.serverId })} className="menu-item flex w-full items-start gap-2 rounded-[6px] px-1.5 py-1 text-left text-[12.5px] outline-none">
                  <TriangleAlert size={14} strokeWidth={1.7} className="mt-0.5 shrink-0 text-warn" /><span className="min-w-0"><span className="block truncate font-medium">{p.title}</span><span className="block truncate text-[11.5px] text-muted">{servers.find((s) => s.id === p.serverId)?.name}</span></span>
                </button>
              ))}
            </section>
          )}
          {servers.length === 0 && <p className="px-1 py-6 text-center text-[12.5px] text-muted">Noch kein Server. Öffne die App und erstelle deinen ersten.</p>}
          {servers.map((s) => {
            const on = s.status === 'running' || s.status === 'starting'
            const last = stats[s.id]?.at(-1)
            return (
              <section key={s.id} data-flyout-server={s.id} className="rounded-[8px] bg-fg/[0.04] p-3">
                <div className="flex items-center gap-2">
                  <span className={clsx('h-2 w-2 shrink-0 rounded-full', on ? 'bg-accent' : s.status === 'crashed' ? 'bg-danger' : 'bg-muted/60')} />
                  <span className="min-w-0 flex-1 truncate text-[13.5px] font-medium">{s.name}</span>
                  <span className="text-[11.5px] text-muted">{s.sleeping ? 'schläft' : s.status === 'running' ? 'läuft' : s.status === 'starting' ? 'startet …' : s.status === 'stopping' ? 'stoppt …' : s.status === 'crashed' ? 'abgestürzt' : 'gestoppt'}</span>
                </div>
                <div className="mt-1.5 flex items-center justify-between text-[12px] text-muted">
                  <span>{s.players.length} Spieler{s.players.length > 0 ? `: ${s.players.slice(0, 3).join(', ')}${s.players.length > 3 ? ' …' : ''}` : ''}</span>
                  {on && last && <span className="font-mono tabular-nums">{Math.round(last.cpu)} % · {(last.ramMb / 1024).toFixed(1)} GB</span>}
                </div>
                <div className="mt-2 flex items-center gap-1">
                  {!on && <button className={iconBtn} aria-label={`${s.name} starten`} data-act="start" onClick={() => void invoke('servers.start', s.id).catch(() => {})}><Play size={14} strokeWidth={1.8} /></button>}
                  {on && <button className={iconBtn} aria-label={`${s.name} stoppen`} data-act="stop" onClick={() => void invoke('servers.stop', s.id).catch(() => {})}><Square size={13} strokeWidth={1.8} /></button>}
                  {on && <button className={iconBtn} aria-label={`${s.name} neu starten`} data-act="restart" onClick={() => void invoke('servers.restart', s.id).catch(() => {})}><RotateCw size={14} strokeWidth={1.7} /></button>}
                </div>
                <Join id={s.id} />
              </section>
            )
          })}
          {active && active.edition === 'java' && <div className="[&_section]:!p-3 [&_svg]:max-w-full"><LiveMap server={active} compact /></div>}
          <form className="flex items-center gap-1.5" onSubmit={(e) => { e.preventDefault(); void send() }} data-flyout-command>
            {running.length > 1 && <select aria-label="Server für den Befehl" value={target?.id ?? ''} onChange={(e) => setPick(e.target.value)} className="h-8 max-w-[110px] rounded-[6px] bg-fg/[0.06] px-1.5 text-[12px] outline-none">{running.map((s) => <option key={s.id} value={s.id}>{s.name}</option>)}</select>}
            <input value={cmd} onChange={(e) => setCmd(e.target.value)} disabled={!target} placeholder={target ? `Befehl an ${target.name}` : 'Kein Server läuft'} aria-label="Befehl senden" className="h-8 min-w-0 flex-1 select-text rounded-[6px] bg-fg/[0.06] px-2.5 text-[12.5px] outline-none placeholder:text-muted focus-visible:ring-1 focus-visible:ring-accent/60 disabled:opacity-50" />
            <button type="submit" disabled={!target || !cmd.trim()} aria-label="Befehl senden" className={iconBtn}><Send size={14} strokeWidth={1.7} /></button>
          </form>
          <div role="status" aria-live="polite" className="h-4 text-[11.5px] text-muted" data-flyout-feedback>{feedback}</div>
        </div>
      </div>
    </PopupRoot>
  )
}
