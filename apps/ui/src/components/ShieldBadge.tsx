import { ShieldAlert, ShieldCheck, ShieldQuestion } from 'lucide-react'
import clsx from 'clsx'
import type { ModVerdict } from '@trm/core'

export const VERDICT = {
  green: { label: 'Bekannt und unauffällig', icon: ShieldCheck, tone: 'text-accent' },
  yellow: { label: 'Unbekannte Herkunft oder Hinweis', icon: ShieldQuestion, tone: 'text-warn' },
  red: { label: 'Verdächtig', icon: ShieldAlert, tone: 'text-danger' },
} as const

/** Schild-Symbol mit der Ampel eines Mod-Sicherheitschecks. */
export function ShieldBadge({ v, size = 15 }: { v?: ModVerdict; size?: number }) {
  if (!v) return <ShieldQuestion size={size} className="shrink-0 text-muted/50" aria-label="Noch nicht geprüft" />
  const m = VERDICT[v.verdict]
  return <span title={`${m.label}: ${v.summary}`} data-shield={v.verdict} className="inline-flex shrink-0"><m.icon size={size} className={clsx(m.tone)} aria-label={m.label} /></span>
}
