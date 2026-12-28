import { Check, ChevronRight, ShieldCheck, TriangleAlert } from 'lucide-react'
import { useState } from 'react'
import type { Problem } from '@trm/core'
import { useT } from '../lib/i18n'
import { isNavFix, runFix } from '../lib/problemFix'
import { useStore } from '../lib/store'
import { Button } from './ui'
import { SEV, serverName } from './ProblemParts'

const WEIGHT = { critical: 3, error: 2, warn: 1, info: 0 } as const
/** Das wichtigste offene Problem: erst die Schwere, dann das neueste. */
export const topProblem = (all: Record<string, Problem[]>): Problem | null =>
  Object.values(all).flat().filter((p) => p.status === 'open').sort((a, b) => WEIGHT[b.severity] - WEIGHT[a.severity] || b.lastSeen - a.lastSeen)[0] ?? null

/** Der Error-Assistent auf dem Dashboard: ein Problem, eine Lösung. Ohne Problem eine ruhige Bestätigung. */
export function HintCard() {
  const t = useT()
  const p = useStore((s) => topProblem(s.problems))
  const more = useStore((s) => Object.values(s.problemCounts).reduce((a, b) => a + b, 0))
  const setPage = useStore((s) => s.setPage)
  const [busy, setBusy] = useState(false)
  if (!p) {
    return (
      <div className="card flex h-full items-center gap-3.5 px-5 py-4" data-hint="ok">
        <ShieldCheck size={24} strokeWidth={1.7} className="shrink-0 text-accent" />
        <div><div className="text-[14px] font-semibold">{t('hint.ok')}</div><p className="mt-0.5 text-[12.5px] leading-snug text-muted">{t('hint.ok.body')}</p></div>
      </div>
    )
  }
  const soft = p.severity === 'info'
  return (
    <div className="flex h-full flex-col rounded-card border border-warn/20 bg-[var(--hint)] px-5 py-4 shadow-[var(--gloss)]" data-hint={p.defId}>
      <div className="flex items-center gap-1.5 text-[12px] font-semibold text-warn"><TriangleAlert size={13} strokeWidth={2.2} />{soft ? SEV.info.label : t('hint.problem')} · {serverName(p.serverId)}</div>
      <div className="mt-1.5 text-[14.5px] font-semibold leading-snug">{p.title}</div>
      <p className="mt-1 line-clamp-2 text-[12.5px] leading-snug text-dim">{p.explain}</p>
      <div className="mt-auto flex items-center gap-2 pt-3">
        {p.fix && <Button disabled={busy} data-hint-fix onClick={async () => { setBusy(true); try { await runFix(p) } finally { setBusy(false) } }}>{isNavFix(p.fix) || p.fix.kind === 'mod-doctor' ? p.fix.label : <><Check size={14} strokeWidth={2.4} />{t('hint.fix')}</>}</Button>}
        <Button variant="plain" onClick={() => setPage('problems')}>{more > 1 ? t('hint.all', { n: more }) : t('hint.details')}<ChevronRight size={14} strokeWidth={2} /></Button>
      </div>
    </div>
  )
}
