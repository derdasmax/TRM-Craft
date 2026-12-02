import clsx from 'clsx'
import { useEscape } from '../lib/useEscape'
import { useEffect, useState } from 'react'
import { useStore } from '../lib/store'

const TONE = { green: 'bg-accent', yellow: 'bg-warn', red: 'bg-danger', grey: 'bg-muted/60' } as const
const ICON = { ok: '✓', warn: '!', fail: '✗' } as const

/** Gesundheitsampel eines Servers. Klick auf „Warum?“ zeigt die Gründe. */
export function HealthBadge({ id, withLabel = true }: { id: string; withLabel?: boolean }) {
  const h = useStore((s) => s.health[id])
  const [open, setOpen] = useState(false)
  useEscape(() => setOpen(false), open)
  useEffect(() => { if (!open) return; const c = () => setOpen(false); document.addEventListener('click', c); return () => document.removeEventListener('click', c) }, [open])
  if (!h) return null
  return (
    <span className="relative inline-flex items-center" data-health={h.level}>
      <button onClick={(e) => { e.stopPropagation(); setOpen((o) => !o) }} aria-expanded={open} aria-label={`Gesundheit: ${h.label}. Warum?`} className="no-drag inline-flex items-center gap-1.5 rounded-full px-2 py-0.5 text-[12px] text-muted hover:bg-raised hover:text-fg">
        <span className={clsx('h-2.5 w-2.5 rounded-full', TONE[h.level])} aria-hidden />{withLabel && h.label}<span className="text-[11px] underline decoration-dotted underline-offset-2">Warum?</span>
      </button>
      {open && (
        <div role="dialog" aria-label="Gründe" onClick={(e) => e.stopPropagation()} className="page-in hairline absolute left-0 top-full z-30 mt-1.5 w-72 rounded-card bg-surface p-3 text-left shadow-2xl">
          <ul className="space-y-1.5 text-[12.5px]">{h.reasons.map((r, i) => <li key={i} className="flex gap-2"><span className={clsx('w-3 shrink-0 text-center font-bold', r.level === 'ok' ? 'text-accent' : r.level === 'warn' ? 'text-warn' : 'text-danger')}>{ICON[r.level]}</span><span>{r.text}</span></li>)}</ul>
        </div>
      )}
    </span>
  )
}
