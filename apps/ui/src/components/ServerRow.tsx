import clsx from 'clsx'
import { memo } from 'react'
import { useT, type Key } from '../lib/i18n'
import { useRenderCount } from '../lib/renderDebug'
import { useStore } from '../lib/store'
import { loaderLabel } from '../lib/ext'
import { ServerActions } from './ServerActions'
import { ServerIcon } from './ServerIcon'
import { StatusText } from './StatusPill'
import { Counter } from './Counter'
import { num } from '../lib/format'

/** RAM-Anzeige als eigenes Teil: Nur sie hört auf die Messwerte. */
const Ram = memo(function Ram({ id, max }: { id: string; max: number }) {
  const ram = useStore((s) => s.stats[id]?.at(-1)?.ramMb)
  return ram === undefined ? <>{num(max / 1024, 0)} GB</> : <><Counter value={ram / 1024} decimals={1} /> GB</>
})

/** Ein Server als Zeile: Symbol, Name, was gerade los ist, und die eine sinnvolle Aktion. */
export const ServerRow = memo(function ServerRow({ id }: { id: string }) {
  useRenderCount('ServerRow')
  const t = useT()
  const s = useStore((x) => x.servers[id])
  const health = useStore((x) => x.health[id])
  const open = useStore((x) => x.openServer)
  if (!s) return null
  const up = s.status === 'running'
  const bad = health && (health.level === 'red' || health.level === 'yellow') ? health.reasons.find((r) => r.level !== 'ok')?.text : undefined
  return (
    <li className="relative flex items-center gap-4 rounded-[16px] px-3 py-2.5 hover:bg-line/[0.04]" data-server-row={id}>
      <ServerIcon name={s.name} size={42} />
      <div className="min-w-0 flex-1">
        <button onClick={() => open(id)} className="no-drag block max-w-full truncate text-left text-[15px] font-semibold tracking-[-0.01em] after:absolute after:inset-0 after:rounded-[16px]">{s.name}</button>
        <p className="mt-0.5 truncate text-[12.5px] text-muted">
          {loaderLabel(s)} {s.mcVersion}
          {up && <> · {s.maxPlayers ? t('srv.playersOf', { n: s.players.length, m: s.maxPlayers }) : `${s.players.length} ${t('srv.players')}`}{s.edition === 'java' && <> · <Ram id={id} max={s.ramMb} /></>}</>}
          {s.status === 'crashed' && s.lastCrash && <span className="text-danger"> · {s.lastCrash.message}</span>}
          {s.status !== 'crashed' && bad && <span className={clsx(health?.level === 'red' ? 'text-danger' : 'text-warn')}> · {bad}</span>}
        </p>
      </div>
      <span className="hidden c-sm:block"><StatusText status={s.status} sleeping={s.sleeping} /></span>
      <div className="relative z-10"><ServerActions s={s} compact /></div>
      <span className="sr-only">{t(`srv.status.${s.status}` as Key)}</span>
    </li>
  )
})
