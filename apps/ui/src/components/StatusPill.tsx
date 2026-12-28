import clsx from 'clsx'
import type { ServerStatus } from '@trm/core'
import { useT, type Key } from '../lib/i18n'

const tone: Record<ServerStatus, [string, string]> = {
  running: ['bg-accent', 'text-accent'],
  starting: ['bg-warn', 'text-warn'],
  stopping: ['bg-warn', 'text-warn'],
  stopped: ['bg-quiet/70', 'text-muted'],
  crashed: ['bg-danger', 'text-danger'],
}

export function StatusText({ status, sleeping }: { status: ServerStatus; sleeping?: boolean }) {
  const t = useT()
  return <span className={clsx('whitespace-nowrap text-[13px] font-medium', tone[status][1])}>{t((sleeping && status === 'stopped' ? 'srv.sleeps' : `srv.status.${status}`) as Key)}</span>
}

export function StatusPill({ status, sleeping }: { status: ServerStatus; sleeping?: boolean }) {
  return (
    <span className="inline-flex items-center gap-2">
      <span className={clsx('h-2 w-2 rounded-full', tone[status][0], status === 'running' && 'live-dot')} aria-hidden />
      <StatusText status={status} sleeping={sleeping} />
    </span>
  )
}
