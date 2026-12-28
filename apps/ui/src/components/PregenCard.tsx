import { Grid3x3, Pause, Play, X } from 'lucide-react'
import { useCallback, useState } from 'react'
import type { AppEvents, Dimension, PregenPlan, PregenState, ServerView } from '@trm/core'
import { act } from '../lib/act'
import { askConfirm } from '../lib/ask'
import { invoke } from '../lib/bridge'
import { useDuo } from '../lib/duo'
import { fileSize, locale, num } from '../lib/format'
import { useLive } from '../lib/live'
import { useStore } from '../lib/store'
import { Bar } from './Bar'
import { LoadState } from './LoadState'
import { Button, NumberField, Segmented, Switch } from './ui'

export const pregenChunks = (radius: number) => (2 * Math.ceil(radius / 16) + 1) ** 2

export function usePregen(id: string, name: string) {
  const pick = useCallback((p: AppEvents['servers.pregen'], old: PregenState | undefined) => (p.id === id && old ? { ...old, plan: p.plan } : undefined), [id])
  return useLive(() => invoke('pregen.get', id), [id], 'servers.pregen', pick, name)
}

/** Welt vorgenerieren: Umkreis wählen, ein Klick, den Rest macht TRM-Craft. */
export function PregenCard({ server }: { server: ServerView }) {
  const l = useDuo()
  const notify = useStore((s) => s.notify)
  const q = usePregen(server.id, l('Vorgenerieren laden', 'Loading pre-generation'))
  const [radius, setRadius] = useState(2000)
  const [dimension, setDimension] = useState<Dimension>('overworld')
  const [mode, setMode] = useState<PregenPlan['mode']>('night')
  const [from, setFrom] = useState('02:00')
  const [to, setTo] = useState('07:00')
  const [wake, setWake] = useState(true)
  const [busy, setBusy] = useState(false)
  if (q.status !== 'ready' || !q.data) return <LoadState q={q} />
  const s = q.data, p = s.plan
  if (!s.supported) return null
  const run = async (fn: () => Promise<PregenState>, msg?: string) => { setBusy(true); const r = await act(fn); setBusy(false); if (r) { q.set(r); if (msg) notify(msg) } }
  const dims: Record<Dimension, string> = { overworld: l('Oberwelt', 'Overworld'), nether: 'Nether', end: l('Ende', 'The End') }
  const chunks = pregenChunks(radius), bytes = chunks * s.chunkBytes
  const tight = s.freeBytes !== null && bytes > s.freeBytes * 0.8
  const open = p && p.state !== 'done'
  const title = <div className="flex items-start gap-4">
    <Grid3x3 size={22} strokeWidth={1.5} className="mt-0.5 shrink-0 text-accent" />
    <div className="min-w-0 flex-1"><h2 className="text-[14px] font-semibold">{l('Welt vorgenerieren', 'Pre-generate world')}</h2>
      <p className="mt-0.5 text-[12.5px] leading-snug text-muted">{l('Neue Gebiete entstehen schon vorher statt beim Erkunden. Das nimmt die Ruckler beim Laufen und Fliegen.', 'New areas are created in advance instead of while exploring. That removes stutter when walking and flying.')}</p></div>
  </div>
  if (open) {
    const state = p.state === 'running' ? l('läuft', 'running') : p.state === 'paused' ? l('angehalten', 'paused') : l('wartet', 'waiting')
    const plan = p.mode === 'night' ? `${l('nachts', 'at night')} ${p.from}–${p.to}` : p.mode === 'empty' ? l('wenn niemand online ist', 'while nobody is online') : l('sofort', 'right away')
    return (
      <section className="card p-5" data-pregen={p.state}>
        {title}
        <div className="mt-5 flex flex-wrap items-baseline justify-between gap-x-4 gap-y-1"><span className="text-[27px] font-bold leading-none tracking-[-0.022em] tabular-nums">{num(p.percent, p.percent < 10 ? 1 : 0)} %</span>
          <span className="text-[12.5px] text-muted">{dims[p.dimension]} · {num(p.radius)} {l('Blöcke Umkreis', 'blocks radius')} · {plan}</span></div>
        <div className="mt-3"><Bar value={p.percent} label={l('Fortschritt', 'Progress')} /></div>
        <p className="mt-2.5 text-[12.5px] text-muted" role="status">{state}{p.state === 'running' && p.rate > 0 ? ` · ${num(p.rate, p.rate < 10 ? 1 : 0)} ${l('Chunks je Sekunde', 'chunks per second')}` : ''}{p.eta ? ` · ${l('noch', 'left')} ${p.eta}` : ''}{p.note ? ` · ${p.note}` : ''}</p>
        <div className="mt-4 flex flex-wrap gap-2">
          {p.state === 'paused' ? <Button disabled={busy} onClick={() => void run(() => invoke('pregen.resume', server.id))}><Play size={13} />{l('Weitermachen', 'Resume')}</Button>
            : <Button variant="ghost" disabled={busy} onClick={() => void run(() => invoke('pregen.pause', server.id))}><Pause size={14} />{l('Anhalten', 'Pause')}</Button>}
          <Button variant="plain" disabled={busy} onClick={async () => { if (await askConfirm(l('Vorgenerieren beenden? Was schon fertig ist, bleibt in der Welt.', 'Stop pre-generating? What is finished stays in the world.'), { confirm: l('Beenden', 'Stop') })) void run(() => invoke('pregen.cancel', server.id)) }}><X size={14} />{l('Beenden', 'Stop')}</Button>
        </div>
      </section>
    )
  }
  return (
    <section className="card p-5" data-pregen="new">
      {title}
      {p?.state === 'done' && <p className="mt-4 rounded-tile bg-accent/[0.12] px-4 py-2.5 text-[13px]" role="status">✓ {dims[p.dimension]}: {num(p.radius)} {l('Blöcke Umkreis sind fertig.', 'blocks radius are done.')}</p>}
      <div className="mt-5 grid gap-x-8 gap-y-4 c-sm:grid-cols-2">
        <div className="min-w-0"><span className="mb-1.5 block text-[12.5px] text-muted">{l('Umkreis um den Spawn (Blöcke)', 'Radius around spawn (blocks)')}</span>
          <div className="flex flex-wrap items-center gap-2"><NumberField min={100} max={s.maxRadius} value={radius} onCommit={setRadius} label={l('Umkreis in Blöcken', 'Radius in blocks')} className="w-24" />
            {[1000, 2000, 5000].map((r) => <Button key={r} size="sm" variant={radius === r ? 'primary' : 'ghost'} aria-pressed={radius === r} onClick={() => setRadius(r)}>{num(r)}</Button>)}</div></div>
        <div className="min-w-0"><span className="mb-1.5 block text-[12.5px] text-muted">{l('Wo?', 'Where?')}</span><Segmented id="pregen-dim" label={l('Welt', 'World')} value={dimension} onChange={setDimension} options={(['overworld', 'nether', 'end'] as const).map((v) => ({ value: v, label: dims[v] }))} /></div>
        <div className="min-w-0 c-sm:col-span-2"><span className="mb-1.5 block text-[12.5px] text-muted">{l('Wann?', 'When?')}</span>
          <div className="flex flex-wrap items-center gap-3"><Segmented id="pregen-mode" label={l('Wann?', 'When?')} value={mode} onChange={setMode} options={[{ value: 'night', label: l('Nachts', 'At night') }, { value: 'empty', label: l('Wenn niemand online ist', 'When nobody is online') }, { value: 'now', label: l('Sofort', 'Now') }]} />
            {mode === 'night' && <span className="flex items-center gap-2 text-[13px] text-muted"><input type="time" value={from} onChange={(e) => e.target.value && setFrom(e.target.value)} aria-label={l('von', 'from')} className="field w-[124px]" />–<input type="time" value={to} onChange={(e) => e.target.value && setTo(e.target.value)} aria-label={l('bis', 'to')} className="field w-[124px]" /></span>}</div></div>
      </div>
      <label className="mt-4 flex items-center justify-between gap-4 border-t border-line/[0.06] pt-4"><span className="text-[13px]">{l('Server dafür starten und danach wieder stoppen', 'Start the server for this and stop it afterwards')}</span><Switch label={l('Server dafür starten', 'Start the server for this')} checked={wake} onChange={setWake} /></label>
      <div className="mt-4 flex flex-wrap items-center justify-between gap-3">
        <span className={tight ? 'text-[12.5px] text-warn' : 'text-[12.5px] text-muted'}>{chunks.toLocaleString(locale())} Chunks, {l('etwa', 'about')} {fileSize(bytes)}{s.freeBytes !== null ? ` ${l('von', 'of')} ${fileSize(s.freeBytes)} ${l('frei', 'free')}` : ''}{s.installed ? '' : ` · ${l('Chunky wird mitinstalliert', 'Chunky gets installed too')}`}</span>
        <Button disabled={busy} onClick={() => void run(() => invoke('pregen.start', { id: server.id, radius, dimension, mode, wake, ...(mode === 'night' ? { from, to } : {}) }), mode === 'now' ? l('Es geht los.', 'Here we go.') : l('Geplant. TRM-Craft fängt von selbst an.', 'Planned. TRM-Craft starts on its own.'))}>{busy ? l('Wird vorbereitet …', 'Preparing …') : l('Vorgenerieren', 'Pre-generate')}</Button>
      </div>
    </section>
  )
}
