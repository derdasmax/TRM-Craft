import clsx from 'clsx'
import { Info, Sparkles, Wrench } from 'lucide-react'
import { useMemo } from 'react'
import { groupChangelog } from '../lib/changelog'
import { useT } from '../lib/i18n'

const ICON = { new: Sparkles, fix: Wrench, other: Info } as const

/** Änderungen einer Version, nach „Neu“ und „Behoben“ sortiert. */
export function Changelog({ notes }: { notes: string }) {
  const t = useT()
  const groups = useMemo(() => groupChangelog(notes), [notes])
  if (!groups.length) return <p className="text-[13px] text-muted">{t('upd.dialog.nonotes')}</p>
  return (
    <div className="select-text space-y-4">
      {groups.map((g, i) => {
        const Icon = ICON[g.kind]
        return (
          <section key={i}>
            <h4 className="mb-1.5 flex items-center gap-2 text-[13px] font-semibold"><Icon size={14} strokeWidth={2} className={clsx(g.kind === 'fix' ? 'text-warn' : 'text-accent')} />{g.title || t('upd.dialog.changelog')}</h4>
            <ul className="space-y-1.5 pl-[22px] text-[13px] leading-snug text-dim">{g.items.map((it, k) => <li key={k} className="relative before:absolute before:-left-3 before:top-[7px] before:h-1 before:w-1 before:rounded-full before:bg-quiet">{it}</li>)}</ul>
          </section>
        )
      })}
    </div>
  )
}
