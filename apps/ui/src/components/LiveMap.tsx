import { useEffect, useMemo, useState } from 'react'
import type { ServerView } from '@trm/core'
import { invoke } from '../lib/bridge'
import { useT } from '../lib/i18n'

type Pos = { name: string; x: number; y: number; z: number; dim: string }
const COLORS = ['#34d399', '#60a5fa', '#f472b6', '#fbbf24', '#a78bfa', '#fb923c', '#2dd4bf', '#f87171']

/** Live-Karte: zeigt, wo die Spieler gerade stehen (Draufsicht, X/Z). Ohne Gelände – für das Gelände gibt es Dynmap im Tab „Welten“. */
export function LiveMap({ server, compact = false }: { server: ServerView; compact?: boolean }) {
  const t = useT()
  const SIZE = compact ? 170 : 320
  const [pos, setPos] = useState<Pos[]>([])
  const [dim, setDim] = useState('overworld')
  const live = server.status === 'running' && server.edition === 'java'
  useEffect(() => {
    if (!live) { setPos([]); return }
    let stop = false
    const tick = () => invoke('players.positions', server.id).then((p) => { if (!stop) setPos(p) }).catch(() => {})
    void tick(); const i = setInterval(tick, 3000)
    return () => { stop = true; clearInterval(i) }
  }, [live, server.id])

  const dims = useMemo(() => [...new Set(pos.map((p) => p.dim))], [pos])
  const cur = dims.includes(dim) ? dim : (dims[0] ?? 'overworld')
  const shown = pos.filter((p) => p.dim === cur)
  const extent = Math.max(32, ...shown.flatMap((p) => [Math.abs(p.x), Math.abs(p.z)])) * 1.25
  const px = (v: number) => SIZE / 2 + (v / extent) * (SIZE / 2)
  return (
    <section className="glass rounded-card p-5" data-livemap={shown.length}>
      <div className="mb-3 flex items-center justify-between gap-3">
        <h3 className="text-[14px] font-medium">{t('map.title')}</h3>
        {dims.length > 1 && <div className="flex gap-1">{dims.map((d) => <button key={d} onClick={() => setDim(d)} className={`no-drag rounded-ctl px-2 py-1 text-[12px] ${d === cur ? 'bg-accent/15 text-accent' : 'text-muted hover:text-fg'}`}>{d}</button>)}</div>}
      </div>
      {!live ? <p className="text-[12.5px] text-muted">{server.edition === 'java' ? t('map.offline') : t('map.bedrock')}</p> : (
        <div className={compact ? 'flex gap-3' : 'flex flex-wrap gap-5'}>
          <svg viewBox={`0 0 ${SIZE} ${SIZE}`} width={SIZE} height={SIZE} role="img" aria-label={t('map.title')} className="shrink-0 rounded-ctl bg-raised/60">
            {[0.25, 0.5, 0.75].map((f) => <g key={f} stroke="currentColor" className="text-line/10"><line x1={SIZE * f} y1={0} x2={SIZE * f} y2={SIZE} /><line y1={SIZE * f} x1={0} y2={SIZE * f} x2={SIZE} /></g>)}
            <circle cx={SIZE / 2} cy={SIZE / 2} r={3} className="fill-muted" />
            {shown.map((p, i) => <g key={p.name}><circle cx={px(p.x)} cy={px(p.z)} r={7} fill={COLORS[i % COLORS.length]} stroke="#0008" /><text x={px(p.x)} y={px(p.z) - 11} textAnchor="middle" fontSize="11" className="fill-fg">{p.name}</text></g>)}
          </svg>
          <ul className={compact ? 'min-w-0 flex-1 space-y-1 text-[11.5px]' : 'min-w-[180px] flex-1 space-y-1.5 text-[12.5px]'}>
            {shown.length === 0 && <li className="text-muted">{t('map.empty')}</li>}
            {shown.map((p, i) => <li key={p.name} className="flex items-center gap-2"><span className="h-2.5 w-2.5 rounded-full" style={{ background: COLORS[i % COLORS.length] }} /><span className="font-medium">{p.name}</span>{!compact && <span className="font-mono text-muted">{Math.round(p.x)} / {Math.round(p.y)} / {Math.round(p.z)}</span>}</li>)}
          </ul>
        </div>
      )}
      {!compact && <p className="mt-3 text-[11.5px] text-muted">{t('map.note')}</p>}
    </section>
  )
}
