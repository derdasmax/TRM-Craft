import { ChevronRight } from 'lucide-react'
import type { ReactNode } from 'react'

/** Aufklappbare Hilfe, direkt dort, wo man sie braucht. */
export function Guide({ title, children, open }: { title: string; children: ReactNode; open?: boolean }) {
  return (
    <details className="group rounded-tile bg-line/[0.05] text-[13px]" open={open}>
      <summary className="no-drag flex cursor-pointer list-none items-center gap-2 rounded-tile px-4 py-2.5 font-medium [&::-webkit-details-marker]:hidden"><ChevronRight size={14} strokeWidth={2} className="shrink-0 text-muted transition-transform duration-200 ease-spring group-open:rotate-90" />{title}</summary>
      <div className="select-text space-y-2 px-4 pb-3.5 pl-10 leading-relaxed text-dim [&_li]:mb-1 [&_ol]:list-decimal [&_ol]:pl-4">{children}</div>
    </details>
  )
}
