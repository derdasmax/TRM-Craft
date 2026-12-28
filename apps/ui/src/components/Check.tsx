import clsx from 'clsx'
import { Check as Tick } from 'lucide-react'
import type { ReactNode } from 'react'

/** Ankreuzfeld mit Beschriftung. */
export function CheckBox({ checked, onChange, children, className, ...rest }: { checked: boolean; onChange: (v: boolean) => void; children: ReactNode; className?: string; 'aria-label'?: string } & Record<`data-${string}`, string | boolean | undefined>) {
  return (
    <div className={clsx('flex items-start gap-3 text-[13.5px] leading-snug', className)}>
      <button type="button" role="checkbox" aria-checked={checked} aria-label={typeof children === 'string' ? children : undefined} onClick={() => onChange(!checked)} className={clsx('press no-drag mt-px grid h-[20px] w-[20px] shrink-0 place-items-center rounded-[7px] border', checked ? 'border-accent bg-accent text-accent-fg' : 'border-line/20 bg-line/[0.06]')} {...rest}>{checked && <Tick size={13} strokeWidth={3.2} />}</button>
      <span className="cursor-pointer" onClick={(e) => { if (!(e.target as HTMLElement).closest('button, a')) onChange(!checked) }}>{children}</span>
    </div>
  )
}
