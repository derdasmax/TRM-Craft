import { motion } from 'framer-motion'
import { useEffect, useMemo, useState } from 'react'
import clsx from 'clsx'
import type { ServerView } from '@trm/core'
import { ServerActions } from './ServerActions'
import { StatusPill } from './StatusPill'
import { Counter } from './Counter'
import { formatUptime } from '../lib/act'
import { useT } from '../lib/i18n'
import { Spark } from './Spark'
import { useStore } from '../lib/store'

function useNow(active: boolean) {
  const [now, setNow] = useState(() => Date.now())
  useEffect(() => {
    if (!active) return
    const i = setInterval(() => setNow(Date.now()), 1000)
    return () => clearInterval(i)
  }, [active])
  return now
}

/** Farbiges Symbol aus dem Servernamen, falls kein eigenes Icon gesetzt ist. */
export function ServerIcon({ name, size = 44 }: { name: string; size?: number }) {
  const hue = useMemo(() => [...name].reduce((h, c) => (h * 31 + c.charCodeAt(0)) % 360, 7), [name])
  return (
    <span className="grid shrink-0 place-items-center rounded-[10px] font-display text-[15px] font-semibold text-white/90" style={{ width: size, height: size, background: `linear-gradient(145deg, hsl(${hue} 45% 38%), hsl(${(hue + 30) % 360} 40% 24%))` }} aria-hidden>
      {name.trim().slice(0, 1).toUpperCase() || 'S'}
    </span>
  )
}

export function ServerCard({ s, index, focused, onFocus }: { s: ServerView; index: number; focused?: boolean; onFocus?: () => void }) {
  const t = useT()
  const open = useStore((x) => x.openServer)
  const now = useNow(s.status === 'running')
  const samples = useStore((x) => x.stats[s.id])
  const last = samples?.[samples.length - 1]
  const up = s.status === 'running'
  const Metric = ({ label, children }: { label: string; children: React.ReactNode }) => (
    <span className="flex flex-col gap-0.5 text-[11.5px] text-muted">{label}<span className="font-mono text-[13px] tabular-nums text-fg">{children}</span></span>
  )
  return (
    <motion.div
      layout
      initial={{ opacity: 0, y: 10 }}
      animate={{ opacity: 1, y: 0 }}
      whileHover={{ y: -2 }}
      transition={{ delay: Math.min(index, 6) * 0.04, duration: 0.25, ease: [0.23, 1, 0.32, 1] }}
      onClick={() => { onFocus?.(); open(s.id) }}
      className={clsx(
        'group flex cursor-pointer flex-col rounded-card border p-4 transition-colors duration-150',
        up ? 'border-[#23402F] bg-gradient-to-b from-[#121C16] to-surface' : 'border-line/[0.075] bg-surface',
        focused && 'ring-1 ring-accent/40',
      )}
    >
      <div className="flex items-start gap-3">
        <ServerIcon name={s.name} />
        <div className="min-w-0 flex-1">
          <h3 className="truncate font-display text-[15.5px] font-semibold">{s.name}</h3>
          <p className="truncate text-[12px] text-muted">{s.loader} {s.mcVersion}{s.crossplay ? ' · Java + Bedrock' : s.edition === 'bedrock' ? ' · Bedrock' : ' · Java'}</p>
        </div>
        <StatusPill status={s.status} />
      </div>

      <div className="mt-3 h-14">
        {up && samples && samples.length > 2 ? <Spark label="" unit="%" data={samples.map((x) => x.cpu)} /> : (
          <div className="grid h-full place-items-center rounded-ctl border border-dashed border-line/10 text-[12px] text-muted">
            {s.status === 'crashed' && s.lastCrash ? <span className="px-3 text-danger">{s.lastCrash.message}</span> : s.startedAt ? formatUptime(now - s.startedAt) : t('srv.status.stopped')}
          </div>
        )}
      </div>

      <div className="mt-3 flex items-end justify-between gap-3">
        <Metric label={t('srv.players')}><Counter value={s.players.length} /></Metric>
        <Metric label="RAM">{last ? <><Counter value={last.ramMb / 1024} decimals={1} /> GB</> : s.edition === 'java' ? `${(s.ramMb / 1024).toFixed(0)} GB` : '–'}</Metric>
        <Metric label="CPU">{last && up ? <><Counter value={last.cpu} /> %</> : '–'}</Metric>
      </div>

      <div className="mt-4"><ServerActions s={s} compact wide /></div>
    </motion.div>
  )
}
