import { HardDrive, RotateCcw, Trash2, TriangleAlert } from 'lucide-react'
import clsx from 'clsx'
import { useEffect, useMemo, useState } from 'react'
import type { CleanItem, StorageReport, TrashEntry } from '@trm/core'
import { Button, Row, Switch } from '../components/ui'
import { act } from '../lib/act'
import { invoke } from '../lib/bridge'
import { useStore } from '../lib/store'

const gb = (b: number) => (b >= 1073741824 ? `${(b / 1073741824).toFixed(1)} GB` : b >= 1048576 ? `${(b / 1048576).toFixed(0)} MB` : `${Math.max(1, Math.round(b / 1024))} KB`)
const COLORS = ['bg-accent', 'bg-sky-400', 'bg-amber-400', 'bg-violet-400', 'bg-rose-400', 'bg-teal-300', 'bg-orange-400', 'bg-slate-400', 'bg-lime-300']
const KIND: Record<CleanItem['kind'], string> = { 'old-backup': 'Alte Backups', 'unused-java': 'Ungenutzte Java-Versionen', 'old-log': 'Alte Logs', 'crash-report': 'Alte Crash-Reports', cache: 'Cache und abgebrochene Downloads', 'orphan-server': 'Ordner gelöschter Server', tiles: 'Karten-Kacheln gelöschter Welten', 'duplicate-mod': 'Doppelte Mod-Dateien' }

/** Speicher-Aufräumer: zeigt, wofür der Platz draufgeht, und räumt mit Vorschau und Papierkorb auf. */
export function StoragePage() {
  const [rep, setRep] = useState<StorageReport | null>(null)
  const [trash, setTrash] = useState<TrashEntry[]>([])
  const [error, setError] = useState<string | null>(null)
  const [sel, setSel] = useState<Set<string>>(new Set())
  const [busy, setBusy] = useState(false)
  const auto = useStore((s) => s.settings.storage.autoCleanup)
  const update = useStore((s) => s.update)
  const notify = useStore((s) => s.notify)
  const load = () => {
    setError(null)
    invoke('storage.scan').then((r) => { setRep(r); setSel(new Set(r.items.filter((i) => !i.risky).map((i) => i.id))) }).catch((e: Error) => setError(e.message))
    invoke('storage.trash').then(setTrash).catch(() => {})
  }
  useEffect(load, [])
  const total = useMemo(() => rep?.breakdown.reduce((n, b) => n + b.bytes, 0) ?? 0, [rep])
  const saving = useMemo(() => rep?.items.filter((i) => sel.has(i.id)).reduce((n, i) => n + i.bytes, 0) ?? 0, [rep, sel])
  const groups = useMemo(() => { const m = new Map<CleanItem['kind'], CleanItem[]>(); for (const i of rep?.items ?? []) m.set(i.kind, [...(m.get(i.kind) ?? []), i]); return [...m] }, [rep])
  const clean = async () => {
    if (!sel.size || !window.confirm(`${sel.size} Einträge (${gb(saving)}) in den Papierkorb verschieben?\n\nSie bleiben 7 Tage wiederherstellbar. Aktive Welten, laufende Server und das neueste Backup jedes Servers werden nie angefasst.`)) return
    setBusy(true)
    const r = await act(() => invoke('storage.cleanup', [...sel]))
    setBusy(false)
    if (r) { notify(`${r.removed} Einträge aufgeräumt: ${gb(r.bytes)} frei${r.skipped.length ? ` (${r.skipped.length} übersprungen)` : ''}.`); load() }
  }
  return (
    <div className="mx-auto max-w-4xl p-8">
      <div className="mb-5"><h1 className="font-display text-[24px] font-semibold tracking-tight">Speicher</h1><p className="mt-1 text-[13px] text-muted">Wofür TRM-Craft Platz belegt, und was sich gefahrlos aufräumen lässt.</p></div>
      {error && <div className="mb-4 rounded-card bg-danger/10 p-4 text-[13px]" role="alert" data-state="error">{error}<div className="mt-2"><Button variant="ghost" onClick={load}>Erneut versuchen</Button></div></div>}
      {!rep && !error && <div className="space-y-3" data-state="loading"><div className="skeleton h-24 rounded-card" /><div className="skeleton h-40 rounded-card" /></div>}
      {rep && (
        <>
          {rep.freeGb !== null && rep.freeGb < 10 && <div className="mb-4 flex gap-3 rounded-card bg-warn/10 p-3 text-[13px]" role="alert" data-storage="low"><TriangleAlert size={18} className="mt-0.5 shrink-0 text-warn" /><p>Auf dem Laufwerk sind nur noch {rep.freeGb.toFixed(1)} GB frei. Unter 10 GB wird es eng: Backups und Welten brauchen Platz.</p></div>}
          <section className="glass mb-6 rounded-card p-5" data-storage="chart">
            <div className="mb-3 flex items-baseline justify-between"><div className="font-display text-[16px] font-semibold">{gb(total)} belegt</div>{rep.freeGb !== null && <div className="text-[12.5px] text-muted"><HardDrive size={13} className="mr-1 inline" />{rep.freeGb.toFixed(0)} GB frei{rep.totalGb ? ` von ${rep.totalGb.toFixed(0)} GB` : ''}</div>}</div>
            <div className="flex h-3 overflow-hidden rounded-full bg-raised" role="img" aria-label="Aufteilung des belegten Speichers">{rep.breakdown.map((b, i) => <div key={b.key} className={COLORS[i % COLORS.length]} style={{ width: `${Math.max(1, (b.bytes / Math.max(1, total)) * 100)}%` }} title={`${b.label}: ${gb(b.bytes)}`} />)}</div>
            <ul className="mt-3 grid gap-x-6 gap-y-1.5 text-[12.5px] sm:grid-cols-2 lg:grid-cols-3">{rep.breakdown.map((b, i) => <li key={b.key} className="flex items-center gap-2"><span className={clsx('h-2.5 w-2.5 rounded-sm', COLORS[i % COLORS.length])} /><span className="flex-1">{b.label}</span><span className="font-mono tabular-nums text-muted">{gb(b.bytes)}</span></li>)}</ul>
          </section>
          <section className="mb-6">
            <div className="mb-2 flex flex-wrap items-center justify-between gap-2"><h2 className="font-display text-[16px] font-semibold">Aufräumbar</h2><div className="flex items-center gap-3"><span className="text-[13px]" data-storage="saving">Du sparst <b>{gb(saving)}</b></span><Button onClick={() => void clean()} disabled={busy || !sel.size}><Trash2 size={14} />Aufräumen</Button></div></div>
            {groups.length === 0 ? <div className="pixel-grid hairline rounded-card px-6 py-10 text-center text-[13px] text-muted" data-empty="storage">Nichts zum Aufräumen gefunden. Alles ist ordentlich.</div> : groups.map(([kind, items]) => (
              <div key={kind} className="mb-4"><h3 className="mb-1 text-[12px] font-semibold uppercase tracking-[0.1em] text-muted">{KIND[kind]} <span className="font-mono normal-case">({gb(items.reduce((n, i) => n + i.bytes, 0))})</span></h3>
                <ul className="divide-y divide-line/[0.08] rounded-card bg-surface hairline">{items.map((i) => (
                  <li key={i.id} className="flex items-center gap-3 px-4 py-2.5 text-[13px]" data-clean={i.kind}>
                    <input type="checkbox" aria-label={i.label} checked={sel.has(i.id)} onChange={(e) => setSel((s) => { const n = new Set(s); if (e.target.checked) n.add(i.id); else n.delete(i.id); return n })} className="no-drag accent-[rgb(var(--accent))]" />
                    <div className="min-w-0 flex-1"><div className="truncate">{i.label}</div><div className="truncate text-[12px] text-muted">{i.detail}{i.risky ? ' · Achtung: kann Welten enthalten' : ''}</div></div>
                    <span className="font-mono text-[12px] tabular-nums text-muted">{gb(i.bytes)}</span>
                  </li>))}</ul></div>))}
          </section>
        </>
      )}
      <section className="mb-6"><h2 className="mb-2 font-display text-[16px] font-semibold">Papierkorb</h2>
        {trash.length === 0 ? <p className="text-[13px] text-muted">Leer. Aufgeräumtes bleibt hier 7 Tage wiederherstellbar.</p> : (
          <ul className="divide-y divide-line/[0.08] rounded-card bg-surface hairline">{trash.map((t) => (
            <li key={t.id} className="flex items-center gap-3 px-4 py-2.5 text-[13px]" data-trash={t.id}><div className="min-w-0 flex-1"><div className="truncate">{t.label}</div><div className="text-[12px] text-muted">{gb(t.bytes)} · gelöscht {new Date(t.deletedAt).toLocaleDateString()}</div></div>
              <Button variant="ghost" className="h-8 px-3 text-[12.5px]" onClick={async () => { const ok = await act(() => invoke('storage.restore', t.id)); notify(ok ? 'Wiederhergestellt.' : 'Das ging nicht: Am alten Ort liegt schon etwas.'); load() }}><RotateCcw size={13} />Wiederherstellen</Button></li>))}</ul>
        )}
        {trash.length > 0 && <div className="mt-2"><Button variant="ghost" onClick={async () => { if (window.confirm('Papierkorb endgültig leeren? Das kann nicht rückgängig gemacht werden.')) { await act(() => invoke('storage.emptyTrash')); load() } }}>Papierkorb leeren</Button></div>}
      </section>
      <Row title="Automatisch aufräumen" hint="Täglich nur die sicheren Dinge (alte Backups, Logs, Crash-Reports, Cache). Standardmäßig aus."><Switch label="Automatisch aufräumen" checked={auto} onChange={(v) => void update({ storage: { autoCleanup: v } })} /></Row>
    </div>
  )
}
