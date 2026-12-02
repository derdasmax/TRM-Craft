import { Check, Copy, Info, ShieldCheck, TriangleAlert, X, XCircle } from 'lucide-react'
import { copyText } from '../lib/clipboard'
import clsx from 'clsx'
import { useEffect, useState } from 'react'
import type { Problem, ProblemSeverity } from '@trm/core'
import { Button } from './ui'
import { act } from '../lib/act'
import { invoke } from '../lib/bridge'
import { isNavFix, runFix } from '../lib/problemFix'
import { useStore } from '../lib/store'

export const SEV: Record<ProblemSeverity, { label: string; tone: string }> = {
  critical: { label: 'Kritisch', tone: 'text-danger' }, error: { label: 'Fehler', tone: 'text-danger' }, warn: { label: 'Warnung', tone: 'text-warn' }, info: { label: 'Hinweis', tone: 'text-muted' },
}

export function SeverityIcon({ s, size = 18 }: { s: ProblemSeverity; size?: number }) {
  const Icon = s === 'info' ? Info : s === 'warn' ? TriangleAlert : XCircle
  return <Icon size={size} strokeWidth={1.75} className={clsx('shrink-0', SEV[s].tone)} aria-label={SEV[s].label} />
}

export const serverName = (id: string) => (id === '_app' ? 'TRM-Craft' : useStore.getState().servers[id]?.name ?? 'Gelöschter Server')

/** Aktionen eines Problems: Beheben, Details, Ignorieren. */
export function ProblemActions({ p, onDetails, compact }: { p: Problem; onDetails?: () => void; compact?: boolean }) {
  const [busy, setBusy] = useState(false)
  const never = useStore((s) => s.settings.assistant.autoFix === 'never')
  const open = p.status === 'open'
  return (
    <div className="flex flex-wrap gap-2" data-problem-actions={p.key}>
      {open && p.fix && (
        <Button className={compact ? 'h-8 px-3 text-[12.5px]' : undefined} disabled={busy} onClick={async () => { setBusy(true); await runFix(p); setBusy(false) }} title={never ? 'Automatisches Beheben ist ausgeschaltet. Du bestätigst jede Lösung selbst.' : undefined}>
          {isNavFix(p.fix) || p.fix.kind === 'mod-doctor' ? p.fix.label : <><Check size={14} />Beheben</>}
        </Button>
      )}
      {onDetails && <Button variant="ghost" className={compact ? 'h-8 px-3 text-[12.5px]' : undefined} onClick={onDetails}>Details</Button>}
      {open && <Button variant="ghost" className={compact ? 'h-8 px-3 text-[12.5px]' : undefined} onClick={() => void act(() => invoke('problems.ignore', { serverId: p.serverId, key: p.key }).then(() => useStore.getState().loadProblems(p.serverId)))}>Ignorieren</Button>}
      {!open && <Button variant="ghost" className={compact ? 'h-8 px-3 text-[12.5px]' : undefined} onClick={() => void act(() => invoke('problems.resolve', { serverId: p.serverId, key: p.key }).then(() => useStore.getState().loadProblems(p.serverId)))} disabled>{p.status === 'fixed' ? 'Behoben' : 'Ignoriert'}</Button>}
    </div>
  )
}

/** Details: was ist passiert, warum, die Log-Stelle, Lösungsschritte als Checkliste. */
export function ProblemDetails({ p, onClose }: { p: Problem; onClose: () => void }) {
  const notify = useStore((s) => s.notify)
  const ai = useStore((s) => s.settings.assistant.ai)
  const [done, setDone] = useState<Record<number, boolean>>({})
  const [aiText, setAiText] = useState<string | null>(null)
  useEffect(() => { const on = (e: KeyboardEvent) => { if (e.key === 'Escape') onClose() }; window.addEventListener('keydown', on); return () => window.removeEventListener('keydown', on) }, [onClose])
  const report = async () => {
    const r = await act(() => invoke('problems.report', { serverId: p.serverId, key: p.key }))
    if (r) { await copyText(r).then(() => notify('Fehlerbericht kopiert. Er enthält keine persönlichen Daten.'), () => notify('Kopieren nicht möglich.')) }
  }
  return (
    <div className="overlay-in fixed inset-0 z-40 grid place-items-center bg-bg/85 p-6" data-overlay="problem">
      <div role="dialog" aria-modal="true" aria-labelledby="prob-title" className="page-in hairline flex max-h-[88vh] w-full max-w-2xl flex-col rounded-card bg-surface shadow-2xl">
        <div className="flex items-start gap-3 px-6 pt-5">
          <SeverityIcon s={p.severity} size={22} />
          <div className="min-w-0 flex-1"><h2 id="prob-title" className="font-display text-[18px] font-semibold">{p.title}</h2><div className="text-[12px] text-muted">{SEV[p.severity].label} · {serverName(p.serverId)} · {new Date(p.lastSeen).toLocaleString()}{p.count > 1 ? ` · ${p.count}× aufgetreten` : ''}</div></div>
          <button aria-label="Schließen" onClick={onClose} className="no-drag grid h-8 w-8 place-items-center rounded-ctl text-muted hover:bg-raised hover:text-fg"><X size={16} /></button>
        </div>
        <div className="min-h-0 flex-1 space-y-5 overflow-y-auto px-6 py-5">
          <section><h3 className="mb-1 text-[12px] font-semibold uppercase tracking-[0.12em] text-muted">Was ist passiert?</h3><p className="text-[13.5px]">{p.explain}</p></section>
          <section><h3 className="mb-1 text-[12px] font-semibold uppercase tracking-[0.12em] text-muted">Warum?</h3><p className="text-[13.5px]">{p.cause}</p></section>
          {p.evidence.length > 0 && (
            <section><h3 className="mb-1 text-[12px] font-semibold uppercase tracking-[0.12em] text-muted">Die Stelle im Log</h3>
              <pre className="select-text overflow-auto rounded-ctl bg-black/40 p-3 font-mono text-[11.5px] leading-relaxed">{p.evidence.map((e, i) => <span key={i} className="block whitespace-pre-wrap break-all bg-danger/15 text-fg">{e.text}</span>)}</pre></section>
          )}
          <section><h3 className="mb-1 text-[12px] font-semibold uppercase tracking-[0.12em] text-muted">So behebst du es</h3>
            <ul className="space-y-1.5">{p.steps.map((st, i) => (
              <li key={i}><label className="flex cursor-pointer items-start gap-2.5 text-[13.5px]"><input type="checkbox" checked={!!done[i]} onChange={(e) => setDone((d) => ({ ...d, [i]: e.target.checked }))} className="no-drag mt-1 accent-[rgb(var(--accent))]" /><span className={clsx(done[i] && 'text-muted line-through')}>{st}</span></label></li>
            ))}</ul></section>
          {aiText && <section><h3 className="mb-1 text-[12px] font-semibold uppercase tracking-[0.12em] text-muted">Erklärung der KI (ohne Gewähr)</h3><p className="whitespace-pre-wrap text-[13.5px]">{aiText}</p></section>}
        </div>
        <div className="flex flex-wrap items-center gap-2 border-t border-line/[0.08] px-6 py-4">
          <ProblemActions p={p} />
          <span className="flex-1" />
          {ai && <Button variant="ghost" onClick={async () => { const r = await act(() => invoke('problems.explainAi', { serverId: p.serverId, key: p.key })); if (r) setAiText(r) }}>KI erklären lassen</Button>}
          <Button variant="ghost" onClick={() => void report()}><Copy size={14} />Fehlerbericht kopieren</Button>
        </div>
      </div>
    </div>
  )
}

/** Dezente Karte unten rechts, wenn ein neues Problem erkannt wurde. */
export function ProblemCard() {
  const p = useStore((s) => s.newProblem)
  const dismiss = useStore((s) => s.dismissNewProblem)
  const [details, setDetails] = useState<Problem | null>(null)
  // Hinweise (info) melden sich nicht von selbst: Sie stehen unter „Probleme“.
  const current = useStore((s) => (p ? s.problems[p.serverId]?.find((x) => x.key === p.key) : undefined))
  const show = p && (current ? current.status === 'open' : p.status === 'open') && p.severity !== 'info'
  useEffect(() => { if (!show) return; const t = setTimeout(dismiss, 45_000); return () => clearTimeout(t) }, [show, p?.key, dismiss])
  return (
    <>
      {show && (
        <div className="page-in hairline fixed bottom-6 right-6 z-30 w-[380px] max-w-[calc(100vw-48px)] rounded-card bg-surface p-4 shadow-2xl" role="alert" data-problem-card={p.defId}>
          <div className="flex items-start gap-3">
            <SeverityIcon s={p.severity} />
            <div className="min-w-0 flex-1">
              <div className="text-[11.5px] font-semibold uppercase tracking-[0.1em] text-muted">Problem erkannt · {serverName(p.serverId)}</div>
              <div className="mt-0.5 font-display text-[15px] font-semibold">{p.title}</div>
              <p className="mt-1 line-clamp-3 text-[12.5px] text-muted">{p.explain}</p>
              <div className="mt-3"><ProblemActions p={p} compact onDetails={() => setDetails(p)} /></div>
            </div>
            <button aria-label="Schließen" onClick={dismiss} className="no-drag grid h-7 w-7 place-items-center rounded-ctl text-muted hover:text-fg"><X size={14} /></button>
          </div>
        </div>
      )}
      {details && <ProblemDetails p={details} onClose={() => { setDetails(null); dismiss() }} />}
    </>
  )
}

export function AllClear() {
  return <div className="pixel-grid hairline grid place-items-center gap-2 rounded-card px-6 py-12 text-center text-[13px] text-muted" data-empty="problems"><ShieldCheck size={26} strokeWidth={1.5} className="text-accent" /><div className="font-display text-[15px] font-semibold text-fg">Alles in Ordnung</div>Es wurden keine Probleme erkannt.</div>
}
