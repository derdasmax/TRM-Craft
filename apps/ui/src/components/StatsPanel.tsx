import clsx from 'clsx'
import { BarChart3, Table2 } from 'lucide-react'
import { useMemo, useRef, useState } from 'react'
import type { Statistics } from '@trm/core'
import { invoke } from '../lib/bridge'
import { buckets, delta, ticks, type Bucket } from '../lib/chart'
import { span, useDuo, type Duo } from '../lib/duo'
import { day, locale, num } from '../lib/format'
import { useLoad } from '../lib/load'
import { useStore } from '../lib/store'
import { Head } from './Head'
import { LoadState } from './LoadState'
import { Empty, Kpi, Segmented } from './ui'

const RANGES = ['7', '30', '90', '365'] as const
type Range = (typeof RANGES)[number]
type Measure = 'players' | 'playMs' | 'peak'
const at = (d: string) => new Date(`${d}T12:00:00`)
const short = (d: string) => at(d).toLocaleDateString(locale(), { day: 'numeric', month: 'short' })
const long = (d: string) => at(d).toLocaleDateString(locale(), { weekday: 'short', day: 'numeric', month: 'long' })
const when = (b: Bucket) => (b.from === b.to ? long(b.from) : `${short(b.from)} – ${short(b.to)}`)

/** Das eine große Diagramm: eine Reihe, Säulen ab der Grundlinie. Zeigen, Antippen und Pfeiltasten liefern die genauen Werte. */
function Bars({ list, value, text, label }: { list: Bucket[]; value: (b: Bucket) => number; text: (v: number) => string; label: string }) {
  const [hit, setHit] = useState<number | null>(null)
  const box = useRef<HTMLDivElement>(null)
  const scale = useMemo(() => ticks(Math.max(0, ...list.map(value))), [list, value])
  const top = scale.at(-1) ?? 1
  const b = hit === null ? undefined : list[hit]
  const key = (e: React.KeyboardEvent) => {
    const step = e.key === 'ArrowRight' ? 1 : e.key === 'ArrowLeft' ? -1 : 0
    if (!step) return
    e.preventDefault()
    setHit((h) => Math.max(0, Math.min(list.length - 1, h === null ? list.length - 1 : h + step)))
  }
  const seek = (e: React.PointerEvent) => {
    const r = box.current?.getBoundingClientRect()
    if (r) setHit(Math.max(0, Math.min(list.length - 1, Math.floor(((e.clientX - r.left) / r.width) * list.length))))
  }
  const marks = [0, Math.floor((list.length - 1) / 3), Math.floor(((list.length - 1) * 2) / 3), list.length - 1].filter((v, i, a) => a.indexOf(v) === i)
  return (
    <div className="flex gap-3">
      <div className="relative h-[230px] w-10 shrink-0 text-right text-[11.5px] tabular-nums text-muted" aria-hidden>
        {scale.map((s) => <span key={s} className="absolute right-0 translate-y-1/2" style={{ bottom: `${(s / top) * 100}%` }}>{text(s)}</span>)}
      </div>
      <div className="min-w-0 flex-1">
        <div ref={box} tabIndex={0} role="group" aria-label={`${label}. ${b ? `${when(b)}: ${text(value(b))}` : ''}`} onKeyDown={key} onPointerMove={seek} onPointerDown={seek} onPointerLeave={() => setHit(null)} onBlur={() => setHit(null)} className="no-drag relative h-[230px] touch-pan-y rounded-[6px]" data-chart>
          {scale.map((s) => <div key={s} aria-hidden className="absolute inset-x-0 h-px bg-line/[0.07]" style={{ bottom: `${(s / top) * 100}%` }} />)}
          <div className="absolute inset-0 flex items-end">
            {list.map((x, i) => (
              <div key={x.from} className="flex h-full min-w-0 flex-1 items-end justify-center px-px">
                <div className={clsx('w-full max-w-[24px] rounded-t-[4px] bg-accent', hit !== null && hit !== i && 'opacity-45')} style={{ height: `${(value(x) / top) * 100}%`, minHeight: value(x) > 0 ? 2 : 0 }} />
              </div>
            ))}
          </div>
          {b && hit !== null && (
            <div role="status" className="mat-pop pointer-events-none absolute top-1 z-10 w-max -translate-x-1/2 rounded-[12px] px-3 py-2 text-[12.5px]" style={{ left: `clamp(84px, ${((hit + 0.5) / list.length) * 100}%, calc(100% - 84px))` }}>
              <div className="text-[15px] font-bold tabular-nums">{text(value(b))}</div><div className="text-muted">{when(b)}</div>
            </div>
          )}
        </div>
        <div className="relative mt-2 h-4 text-[11.5px] text-muted" aria-hidden>
          {marks.map((i, n) => list[i] && <span key={i} className={clsx('absolute whitespace-nowrap', n === 0 ? '' : n === marks.length - 1 ? '-translate-x-full' : '-translate-x-1/2')} style={{ left: n === 0 ? 0 : n === marks.length - 1 ? '100%' : `${((i + 0.5) / list.length) * 100}%` }}>{short(list[i].from)}</span>)}
        </div>
      </div>
    </div>
  )
}

/** Wann ist am meisten los? Wochentag × Stunde, eine Farbe, je kräftiger, desto voller. */
function Heat({ heat, l }: { heat: number[][]; l: Duo }) {
  const max = Math.max(0.01, ...heat.flat())
  const names = Array.from({ length: 7 }, (_, i) => new Date(2026, 0, 5 + i).toLocaleDateString(locale(), { weekday: 'short' }))
  const [hit, setHit] = useState<[number, number] | null>(null)
  let best: [number, number] = [0, 0]
  heat.forEach((r, d) => r.forEach((v, h) => { if (v > (heat[best[0]]?.[best[1]] ?? 0)) best = [d, h] }))
  const [d, h] = hit ?? best
  const say = `${names[d]} ${h}–${h + 1} ${l('Uhr', "o'clock")}: ${num(heat[d]?.[h] ?? 0, 1)} ${l('Spieler im Schnitt', 'players on average')}`
  return (
    <section className="card min-w-0 px-5 py-4" data-heat>
      <h2 className="text-[14px] font-semibold">{l('Stoßzeiten', 'Peak hours')}</h2>
      <p className="mb-3 mt-0.5 text-[12.5px] text-muted" role="status">{hit ? say : `${l('Am meisten los', 'Busiest')}: ${say}`}</p>
      <div className="grid gap-[2px]" style={{ gridTemplateColumns: '30px repeat(24, minmax(0, 1fr))' }} onPointerLeave={() => setHit(null)}>
        {heat.map((row, day) => [
          <span key={`n${day}`} className="self-center text-[11.5px] text-muted" aria-hidden>{names[day]}</span>,
          ...row.map((v, hour) => <button key={`${day}-${hour}`} type="button" tabIndex={day === d && hour === h ? 0 : -1} onPointerEnter={() => setHit([day, hour])} onFocus={() => setHit([day, hour])} onBlur={() => setHit(null)}
            onKeyDown={(e) => { const m = { ArrowRight: [0, 1], ArrowLeft: [0, -1], ArrowDown: [1, 0], ArrowUp: [-1, 0] }[e.key]; if (!m) return; e.preventDefault(); const [a, b] = [(day + m[0]! + 7) % 7, (hour + m[1]! + 24) % 24]; e.currentTarget.parentElement?.querySelectorAll('button')[a * 24 + b]?.focus() }}
            aria-label={`${names[day]} ${hour}: ${num(v, 1)}`} className={clsx('no-drag h-5 min-w-0 rounded-[3px] outline-offset-1', day === d && hour === h && 'ring-2 ring-fg/60')} style={{ background: v > 0 ? `rgb(var(--accent) / ${(0.16 + 0.84 * (v / max)).toFixed(2)})` : 'rgb(var(--line) / 0.06)' }} />),
        ])}
        <span aria-hidden />
        {Array.from({ length: 24 }, (_, i) => <span key={i} aria-hidden className="text-[11px] tabular-nums text-muted">{i % 6 === 0 ? i : ''}</span>)}
      </div>
    </section>
  )
}

function Rank({ title, rows, empty }: { title: string; empty: string; rows: { key: string; name: string; part: number; value: string; hint?: string; head?: boolean; go?: () => void }[] }) {
  return (
    <section className="card min-w-0 px-2 pb-2 pt-4">
      <h2 className="px-3 pb-1.5 text-[14px] font-semibold">{title}</h2>
      {rows.length === 0 ? <p className="px-3 pb-3 text-[13px] text-muted">{empty}</p> : <ol className="max-h-[340px] overflow-y-auto">{rows.map((r) => {
        const inner = <>{r.head && <Head name={r.name} size={28} />}
          <span className="min-w-0 flex-1"><span className="flex items-baseline justify-between gap-3"><span className="truncate text-[13.5px] font-medium">{r.name}</span><span className="shrink-0 text-[13px] font-semibold tabular-nums">{r.value}</span></span>
            <span className="mt-1 block h-1 overflow-hidden rounded-full bg-line/[0.07]" aria-hidden><span className="block h-full rounded-full bg-accent" style={{ width: `${Math.max(1, r.part * 100)}%` }} /></span>
            {r.hint && <span className="mt-1 block truncate text-[12px] text-muted">{r.hint}</span>}</span></>
        const cls = 'flex w-full items-center gap-3 rounded-[13px] px-3 py-2 text-left'
        return <li key={r.key}>{r.go ? <button type="button" onClick={r.go} title={r.name} className={clsx(cls, 'no-drag hover:bg-line/[0.05]')}>{inner}</button> : <div className={cls}>{inner}</div>}</li>
      })}</ol>}
    </section>
  )
}

function Delta({ now, before, l, bad }: { now: number; before: number; l: Duo; bad?: boolean }) {
  const d = delta(now, before)
  if (d === null || d === 0) return <>{d === 0 ? l('wie im Zeitraum davor', 'same as before') : l('kein Vergleich möglich', 'nothing to compare')}</>
  return <><span className={bad ? (d > 0 ? 'text-warn' : 'text-accent') : undefined}>{d > 0 ? '+' : '−'}{Math.abs(d)} %</span> {l('zum Zeitraum davor', 'vs. previous period')}</>
}

/** Statistik für einen Server oder für alle zusammen. Die Daten bleiben auf diesem PC. */
export function StatsPanel({ serverId }: { serverId?: string }) {
  const l = useDuo()
  const [range, setRange] = useState<Range>('30')
  const [measure, setMeasure] = useState<Measure>('players')
  const [table, setTable] = useState(false)
  const q = useLoad(() => invoke('statistics.get', { serverId, days: Number(range) }), [serverId, range], l('Statistik laden', 'Loading statistics'))
  // Beim Wechsel des Zeitraums bleibt das alte Bild stehen, statt dass die Seite kurz zusammenfällt.
  const old = useRef<Statistics>()
  if (q.data) old.current = q.data
  const s = q.data ?? (q.status === 'loading' ? old.current : undefined)
  const b = useMemo(() => buckets(s?.days ?? []), [s])
  const value = useMemo(() => (x: Bucket) => (measure === 'playMs' ? x.playMs / 3_600_000 : x[measure]), [measure])
  const text = (v: number) => (measure === 'playMs' ? `${num(v, v > 0 && v < 10 && v % 1 ? 1 : 0)} h` : num(v, v % 1 ? 1 : 0))
  const label = measure === 'players' ? (b.weekly ? l('Spieler am Tag (Wochenschnitt)', 'Players per day (weekly average)') : l('Spieler am Tag', 'Players per day')) : measure === 'peak' ? l('Meiste Spieler gleichzeitig', 'Most players at once') : b.weekly ? l('Gespielte Stunden je Woche', 'Hours played per week') : l('Gespielte Stunden am Tag', 'Hours played per day')
  const names: Record<Range, string> = { 7: l('7 Tage', '7 days'), 30: l('30 Tage', '30 days'), 90: l('3 Monate', '3 months'), 365: l('1 Jahr', '1 year') }
  const picker = <Segmented id="statrange" label={l('Zeitraum', 'Period')} value={range} onChange={setRange} options={RANGES.map((v) => ({ value: v, label: names[v] }))} />
  if (!s) return <div className="space-y-4">{picker}<LoadState q={q} /></div>
  const t = s.totals, p = s.previous
  if (!s.since || (t.runMs === 0 && t.players === 0 && p.runMs === 0)) {
    return <div className="space-y-4">{picker}<Empty icon={BarChart3} title={l('Noch nichts zu sehen', 'Nothing here yet')}>{l('Sobald ein Server läuft, zählt TRM-Craft Spieler, Spielzeit und Laufzeit mit. Alles bleibt auf diesem PC.', 'As soon as a server runs, TRM-Craft counts players, play time and uptime. Everything stays on this PC.')}</Empty></div>
  }
  const best = s.players[0]?.playMs ?? 1, longest = Math.max(1, ...s.servers.map((x) => x.playMs), 1)
  return (
    <div className="space-y-4" data-stats={serverId ?? 'all'} aria-busy={q.status === 'loading'}>
      <div className="flex flex-wrap items-center justify-between gap-3">{picker}<span className="text-[12.5px] text-muted">{l('Gezählt seit', 'Counting since')} {day(at(s.since).getTime())} · {l('nur auf diesem PC', 'on this PC only')}</span></div>
      <div className="grid grid-cols-2 gap-3.5 c-md:grid-cols-4 c-md:gap-4">
        <Kpi label={l('Verschiedene Spieler', 'Different players')} sub={<Delta now={t.players} before={p.players} l={l} />}>{t.players}</Kpi>
        <Kpi label={l('Laufzeit', 'Uptime')} sub={<Delta now={t.runMs} before={p.runMs} l={l} />}>{span(t.runMs)}</Kpi>
        <Kpi label={l('Gespart durch Smart-Start', 'Saved by Smart-Start')} sub={t.sleepMs ? l('so lange schlief der Server', 'time spent asleep') : l('Smart-Start war aus', 'Smart-Start was off')} tone={t.sleepMs ? 'accent' : undefined}>{span(t.sleepMs)}</Kpi>
        <Kpi label={l('Abstürze', 'Crashes')} sub={<Delta now={t.crashes} before={p.crashes} l={l} bad />} tone={t.crashes ? 'warn' : undefined}>{t.crashes}</Kpi>
      </div>
      <section className="card px-5 pb-4 pt-4" data-stats-main>
        <div className="mb-5 flex flex-wrap items-center justify-between gap-3">
          <h2 className="text-[14px] font-semibold">{label}</h2>
          <div className="flex flex-wrap items-center gap-2">
            <Segmented id="statmeasure" label={l('Was zeigen?', 'What to show?')} value={measure} onChange={setMeasure} options={[{ value: 'players', label: l('Spieler', 'Players') }, { value: 'playMs', label: l('Spielzeit', 'Play time') }, { value: 'peak', label: l('Gleichzeitig', 'At once') }]} />
            <button type="button" onClick={() => setTable((v) => !v)} aria-pressed={table} aria-label={l('Als Tabelle', 'As a table')} title={l('Als Tabelle', 'As a table')} className={clsx('press no-drag grid h-9 w-9 place-items-center rounded-full', table ? 'bg-accent/15 text-accent' : 'text-muted hover:bg-line/10 hover:text-fg')}><Table2 size={16} strokeWidth={1.9} /></button>
          </div>
        </div>
        {table ? (
          <div className="max-h-[260px] overflow-auto" tabIndex={0} role="region" aria-label={label}><table className="w-full text-left text-[13px] tabular-nums"><thead className="text-[12px] text-muted"><tr><th className="pb-2 font-medium">{l('Zeit', 'Date')}</th><th className="pb-2 text-right font-medium">{l('Spieler', 'Players')}</th><th className="pb-2 text-right font-medium">{l('Spielzeit', 'Play time')}</th><th className="pb-2 text-right font-medium">{l('Gleichzeitig', 'At once')}</th><th className="pb-2 text-right font-medium">{l('Laufzeit', 'Uptime')}</th></tr></thead>
            <tbody>{[...b.list].reverse().map((x) => <tr key={x.from} className="border-t border-line/[0.06]"><td className="py-1.5">{when(x)}</td><td className="text-right">{num(x.players, x.players % 1 ? 1 : 0)}</td><td className="text-right">{span(x.playMs)}</td><td className="text-right">{x.peak}</td><td className="text-right">{span(x.runMs)}</td></tr>)}</tbody></table></div>
        ) : <Bars list={b.list} value={value} text={text} label={label} />}
      </section>
      <Heat heat={s.heat} l={l} />
      <div className={clsx('grid items-start gap-4', !serverId && 'c-md:grid-cols-2')}>
        <Rank title={l('Aktivste Spieler', 'Most active players')} empty={l('In diesem Zeitraum war niemand online.', 'Nobody was online in this period.')} rows={s.players.slice(0, 20).map((x) => ({ key: x.name, name: x.name, head: true, part: x.playMs / best, value: span(x.playMs), hint: `${x.days} ${x.days === 1 ? l('Tag', 'day') : l('Tage', 'days')}` }))} />
        {!serverId && <Rank title={l('Server im Vergleich', 'Servers compared')} empty={l('Es gibt noch keinen Server.', 'There is no server yet.')} rows={[...s.servers].sort((a, c) => c.playMs - a.playMs).map((x) => ({ key: x.id, name: x.name, part: x.playMs / longest, value: span(x.playMs), hint: `${l('lief', 'ran')} ${span(x.runMs)} · ${x.players} ${l('Spieler', 'players')}${x.crashes ? ` · ${x.crashes} ${x.crashes === 1 ? l('Absturz', 'crash') : l('Abstürze', 'crashes')}` : ''}`, go: () => { const st = useStore.getState(); st.openServer(x.id); st.setServerTab('stats') } }))} />}
      </div>
    </div>
  )
}
