import clsx from 'clsx'
import { memo, useEffect, useMemo, useState } from 'react'
import type { PregenPlan, ServerView } from '@trm/core'
import { invoke, onEvent } from '../lib/bridge'
import { num } from '../lib/format'
import { useT, type Key } from '../lib/i18n'
import { mapView, type Pos } from '../lib/mapView'
import { usePoll } from '../lib/poll'
import { Head } from './Head'
import { Segmented } from './ui'

type Dim = 'overworld' | 'the_nether' | 'the_end'
const DIMS: Dim[] = ['overworld', 'the_nether', 'the_end']

/** Ein Spieler auf der Karte. Er gleitet per CSS zum neuen Ort, React schreibt nur zwei Zahlen. */
const Marker = memo(function Marker({ name, x, y, title }: { name: string; x: number; y: number; title: string }) {
  return (
    <div className="absolute left-1/2 top-1/2 transition-transform duration-[1200ms] ease-spring" style={{ transform: `translate(${(x * 50).toFixed(2)}cqmin, ${(y * 50).toFixed(2)}cqmin)` }} data-player={name} title={title}>
      <div className="flex -translate-x-1/2 -translate-y-1/2 flex-col items-center gap-1">
        <span className="rounded-[9px] shadow-[0_0_0_2px_rgb(255_255_255/0.9),0_4px_12px_rgb(0_0_0/0.4)]"><Head name={name} size={28} /></span>
        <span className="max-w-[110px] truncate rounded-full bg-black/55 px-2 py-px text-[11px] font-semibold text-white">{name}</span>
      </div>
    </div>
  )
})

const GROUND: Record<Dim, string> = {
  overworld: 'radial-gradient(70% 90% at 28% 30%, rgb(46 92 66 / 0.55), transparent 70%), radial-gradient(60% 80% at 78% 72%, rgb(30 74 82 / 0.5), transparent 70%), linear-gradient(160deg, #16261E, #0F1A18)',
  the_nether: 'radial-gradient(70% 90% at 30% 30%, rgb(120 44 34 / 0.55), transparent 70%), radial-gradient(60% 80% at 78% 72%, rgb(96 52 18 / 0.45), transparent 70%), linear-gradient(160deg, #2A1311, #190D0C)',
  the_end: 'radial-gradient(70% 90% at 30% 30%, rgb(88 76 128 / 0.5), transparent 70%), radial-gradient(60% 80% at 78% 72%, rgb(126 122 84 / 0.3), transparent 70%), linear-gradient(160deg, #1C1828, #110F1A)',
}

/** Live-Karte: wo die Spieler gerade stehen (Draufsicht, X/Z). Fragt nur ab, solange jemand hinsieht. `fill` füllt die Kachel. */
export function LiveMap({ server, fill = false }: { server: ServerView; fill?: boolean }) {
  const t = useT()
  const [pos, setPos] = useState<Pos[]>([])
  const [dim, setDim] = useState<Dim>('overworld')
  const live = server.status === 'running' && server.edition === 'java'
  usePoll(async () => setPos(await invoke('players.positions', server.id)), 3000, live, server.id)
  const here = useMemo(() => (live ? pos : []).filter((p) => (DIMS.includes(p.dim as Dim) ? p.dim : 'overworld') === dim), [pos, dim, live])
  const [plan, setPlan] = useState<PregenPlan | null>(null)
  useEffect(() => {
    if (server.edition !== 'java') return
    let alive = true
    invoke('pregen.get', server.id).then((s) => { if (alive) setPlan(s.plan) }).catch(() => {})
    const off = onEvent('servers.pregen', (p) => { if (p.id === server.id) setPlan(p.plan) })
    return () => { alive = false; off() }
  }, [server.id, server.edition])
  // Das Gebiet erscheint nur in der Welt, in der es entsteht, und nur, solange etwas zu tun ist.
  const job = plan && plan.state !== 'done' && plan.dimension === ({ overworld: 'overworld', the_nether: 'nether', the_end: 'end' } as const)[dim] ? plan : null
  const [ax, az] = job?.center ?? [0, 0], radius = job?.radius ?? 0
  const view = useMemo(() => mapView(here, radius ? { x: ax, z: az, radius } : null), [here, ax, az, radius])
  const count = (d: Dim) => (live ? pos.filter((p) => p.dim === d).length : 0)
  const note = server.edition !== 'java' ? t('map.bedrock') : !live ? t('map.offline') : here.length === 0 ? t('map.empty') : null
  return (
    <section className={clsx('relative overflow-hidden rounded-card border border-[var(--edge)] text-fg', fill ? 'h-full min-h-[300px]' : 'h-[340px]')} style={{ background: GROUND[dim] }} data-theme="dark" data-livemap={here.length}>
      <div aria-hidden className="absolute inset-0 opacity-70 [background-image:linear-gradient(rgb(255_255_255/0.05)_1px,transparent_1px),linear-gradient(90deg,rgb(255_255_255/0.05)_1px,transparent_1px)] [background-position:center] [background-size:44px_44px]" />
      <div className="absolute inset-0" style={{ containerType: 'size' }} role="img" aria-label={`${t('map.title')}: ${here.map((p) => p.name).join(', ') || t('map.empty')}`}>
        {job && view.area && view.area.r <= 1 && <div aria-hidden data-pregen-area className="absolute left-1/2 top-1/2 border border-white/45" style={{ width: `${view.area.r * 100}cqmin`, height: `${view.area.r * 100}cqmin`, transform: `translate(-50%, -50%) translate(${view.area.x * 50}cqmin, ${view.area.y * 50}cqmin)` }}><div className="absolute left-1/2 top-1/2 h-full w-full bg-white/[0.13]" style={{ transform: `translate(-50%, -50%) scale(${Math.sqrt(job.percent / 100).toFixed(3)})` }} /></div>}
        {live && view.origin && <div aria-hidden className="absolute left-1/2 top-1/2" style={{ transform: `translate(${view.origin.x * 50}cqmin, ${view.origin.y * 50}cqmin)` }}><span className="absolute h-3 w-3 -translate-x-1/2 -translate-y-1/2 rounded-full border-2 border-white/40" /></div>}
        {view.players.map((p) => <Marker key={p.name} name={p.name} x={p.sx} y={p.sy} title={`${p.name}: ${Math.round(p.x)} / ${Math.round(p.y)} / ${Math.round(p.z)}`} />)}
      </div>
      {job && <span className="absolute bottom-3 right-3 rounded-full bg-black/55 px-3 py-1 text-[11.5px] font-medium text-white" data-pregen-map>{t('map.pregen', { p: num(job.percent, job.percent < 10 ? 1 : 0) })}</span>}
      {note && !(job && !here.length) && <div className="absolute inset-0 grid place-items-center px-10 text-center text-[13px] text-white/75"><p className="max-w-xs text-balance">{note}</p></div>}
      <div className="absolute inset-x-3 top-3 flex flex-wrap items-center justify-between gap-2" data-theme="dark">
        <span className="flex h-9 min-w-0 items-center gap-2 rounded-full bg-black/45 px-3.5 text-[12.5px] font-semibold text-white"><span className={clsx('h-2 w-2 shrink-0 rounded-full', live ? 'live-dot bg-[#3DDC84]' : 'bg-white/40')} aria-hidden /><span className="truncate">{t('map.title')} · {server.name}</span></span>
        <Segmented id={`dim-${server.id}`} label={t('map.dim')} value={dim} onChange={setDim} className="!bg-black/45" options={DIMS.map((d) => ({ value: d, label: t(`map.${d}` as Key), count: count(d) }))} />
      </div>
      {live && here.length > 0 && <span className="absolute bottom-3 left-3 rounded-full bg-black/45 px-3 py-1 font-mono text-[11px] text-white/80" title={t('map.note')}>{t('map.scale', { n: view.extent * 2 })}</span>}
    </section>
  )
}
