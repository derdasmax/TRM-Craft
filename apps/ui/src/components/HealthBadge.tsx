import clsx from 'clsx'
import { CircleHelp } from 'lucide-react'
import { useCallback, useRef, useState } from 'react'
import { useT } from '../lib/i18n'
import { useStore } from '../lib/store'
import { IconButton, Popover } from './ui'

const ICON = { ok: '✓', warn: '!', fail: '✕' } as const

/** Kleines Fragezeichen neben der Gesundheit eines Servers: zeigt, woran die Bewertung liegt. */
export function HealthBadge({ id }: { id: string }) {
  const t = useT()
  const h = useStore((s) => s.health[id])
  const [open, setOpen] = useState(false)
  const ref = useRef<HTMLSpanElement>(null)
  const close = useCallback(() => setOpen(false), [])
  if (!h) return null
  return (
    <span ref={ref} data-health={h.level}>
      <IconButton icon={CircleHelp} size={26} label={t('ov.health.why', { l: h.label })} aria-expanded={open} onClick={() => setOpen((o) => !o)} />
      <Popover open={open} onClose={close} anchor={ref} label={t('ov.health')} width={290} className="p-4">
        <div className="mb-2 text-[14px] font-semibold">{t('ov.health')}: {h.label}</div>
        <ul className="space-y-2 text-[13px] leading-snug">{h.reasons.map((r, i) => <li key={i} className="flex gap-2.5"><span className={clsx('w-3 shrink-0 text-center font-bold', r.level === 'ok' ? 'text-accent' : r.level === 'warn' ? 'text-warn' : 'text-danger')} aria-hidden>{ICON[r.level]}</span><span className="text-dim">{r.text}</span></li>)}</ul>
      </Popover>
    </span>
  )
}
