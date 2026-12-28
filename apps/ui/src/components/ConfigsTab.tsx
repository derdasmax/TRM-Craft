import clsx from 'clsx'
import { ChevronLeft, FileCog, History, Lock, Search, SlidersHorizontal, Undo2 } from 'lucide-react'
import { Suspense, useEffect, useMemo, useState } from 'react'
import { extensionKind, type ConfigDoc, type ConfigEntry, type ConfigFile, type ConfigHit, type ConfigProblem, type ConfigValue, type ServerView } from '@trm/core'
import { act } from '../lib/act'
import { askConfirm } from '../lib/ask'
import { invoke } from '../lib/bridge'
import { groupEntries, nice, parseList, sameValue, type EntryGroup } from '../lib/configForm'
import { useDuo } from '../lib/duo'
import { dateTime, fileSize } from '../lib/format'
import { LazyHost, lazyRetry } from '../lib/lazy'
import { useLoad } from '../lib/load'
import { useStore } from '../lib/store'
import { LoadState } from './LoadState'
import { Button, Empty, Menu, Segmented, Switch } from './ui'

const CodeEditor = lazyRetry(() => import('./CodeEditor'))
const show = (v: ConfigValue) => (Array.isArray(v) ? v.join(', ') : String(v))

/** Ein Wert: Schalter, Zahl, Text oder Liste (eine Zeile je Eintrag). */
function Field({ e, value, onChange, label }: { e: ConfigEntry; value: ConfigValue; onChange: (v: ConfigValue) => void; label: string }) {
  const l = useDuo()
  const [draft, setDraft] = useState<string | null>(null)
  if (e.fixed) return <span className="flex max-w-[280px] items-center gap-2 text-[13px] text-muted" title={l('Nur in der Textansicht änderbar', 'Can only be changed in the text view')}><Lock size={13} className="shrink-0" /><span className="truncate font-mono text-[12.5px]">{show(value)}</span></span>
  if (e.kind === 'bool') return <Switch label={label} checked={value === true} onChange={onChange} />
  if (e.kind === 'list') return <textarea aria-label={label} rows={Math.min(6, Math.max(2, (Array.isArray(value) ? value.length : 1) + 1))} value={draft ?? (Array.isArray(value) ? value.join('\n') : '')} onChange={(x) => { setDraft(x.target.value); onChange(parseList(x.target.value, e.value)) }} onBlur={() => setDraft(null)} placeholder={l('Ein Eintrag je Zeile', 'One entry per line')} className="field !h-auto w-72 max-w-full resize-y py-2 font-mono text-[12.5px]" />
  if (e.kind === 'number') return <input aria-label={label} inputMode="decimal" value={draft ?? String(value)} onChange={(x) => { const t = x.target.value; if (!/^-?\d*([.,]\d*)?$/.test(t)) return; setDraft(t); const n = Number(t.replace(',', '.')); if (t.trim() !== '' && t !== '-' && Number.isFinite(n)) onChange(n) }} onBlur={() => setDraft(null)} className="field w-32 tabular-nums" />
  return <input aria-label={label} value={String(value)} onChange={(x) => onChange(x.target.value)} className="field w-72 max-w-full" />
}

function Editor({ server, file, onBack, jump }: { server: ServerView; file: string; onBack: () => void; jump?: string }) {
  const l = useDuo()
  const notify = useStore((s) => s.notify)
  const dark = document.documentElement.dataset.theme !== 'light'
  const q = useLoad(() => invoke('configs.read', { id: server.id, path: file }), [server.id, file], l('Einstellungen laden', 'Loading settings'))
  const [doc, setDoc] = useState<ConfigDoc | null>(null)
  const [edits, setEdits] = useState<Record<string, { path: string[]; value: ConfigValue }>>({})
  const [text, setText] = useState<string | null>(null)
  const [view, setView] = useState<'form' | 'text'>('form')
  const [problem, setProblem] = useState<ConfigProblem | null>(null)
  const [busy, setBusy] = useState(false)
  const [filter, setFilter] = useState('')
  const take = (d: ConfigDoc) => { setDoc(d); setEdits({}); setText(null); setProblem(d.problem ?? null) }
  useEffect(() => { if (q.data) { take(q.data); if (q.data.problem || !q.data.entries.length) setView('text') } }, [q.data])
  useEffect(() => { if (jump && doc) document.querySelector(`[data-key="${CSS.escape(jump)}"]`)?.scrollIntoView({ block: 'center' }) }, [jump, doc])
  // Beim Tippen prüfen, aber erst nach einer kurzen Pause.
  useEffect(() => {
    if (text === null) return
    let live = true
    const h = setTimeout(() => { void invoke('configs.check', { id: server.id, path: file, text }).then((r) => { if (live) setProblem(r.ok ? null : (r.problem ?? null)) }).catch(() => {}) }, 400)
    return () => { live = false; clearTimeout(h) }
  }, [text, server.id, file])
  const groups = useMemo<EntryGroup[]>(() => groupEntries(doc?.entries ?? [], filter), [doc, filter])
  if (!doc) return <LoadState q={q} />
  const n = Object.keys(edits).length
  const dirty = text !== null ? text !== doc.text : n > 0
  const save = async () => {
    setBusy(true)
    const r = await act(() => invoke('configs.save', { id: server.id, path: file, hash: doc.hash, ...(text !== null ? { text } : { changes: Object.values(edits) }) }))
    setBusy(false)
    if (r) { take(r); notify(r.running ? l('Gespeichert. Wirkt nach dem nächsten Neustart des Servers.', 'Saved. Takes effect after the next server restart.') : l('Gespeichert.', 'Saved.')) }
  }
  const undo = async (version?: string) => { const r = await act(() => invoke('configs.undo', { id: server.id, path: file, version })); if (r) { take(r); notify(l('Der frühere Stand ist wieder da.', 'The earlier version is back.')) } }
  const leave = async () => { if (!dirty || (await askConfirm(l('Änderungen verwerfen? Sie sind noch nicht gespeichert.', 'Discard changes? They are not saved yet.'), { confirm: l('Verwerfen', 'Discard'), danger: true }))) onBack() }
  const swap = async (v: 'form' | 'text') => {
    if (dirty && !(await askConfirm(l('Ansicht wechseln? Speichere zuerst, sonst gehen deine Änderungen verloren.', 'Switch view? Save first or your changes are lost.'), { confirm: l('Ohne Speichern wechseln', 'Switch without saving'), danger: true }))) return
    setEdits({}); setText(null); setProblem(doc.problem ?? null); setView(v)
  }
  return (
    <div data-config={file}>
      <div className="mb-4 flex flex-wrap items-center gap-2.5">
        <Button variant="plain" className="!px-2.5" onClick={() => void leave()}><ChevronLeft size={16} />{l('Alle Dateien', 'All files')}</Button>
        <span className="min-w-0 flex-1 truncate font-mono text-[13px]" title={file}>{file}</span>
        <Segmented id="cfgview" label={l('Ansicht', 'View')} value={view} onChange={(v) => void swap(v)} options={[{ value: 'form', label: l('Formular', 'Form') }, { value: 'text', label: l('Text', 'Text') }]} />
        {doc.history.length > 0 && <Menu label={l('Frühere Stände', 'Earlier versions')} width={250} trigger={(m) => <button type="button" {...m} title={l('Frühere Stände', 'Earlier versions')} className="press no-drag grid h-9 w-9 place-items-center rounded-full text-muted hover:bg-line/10 hover:text-fg"><History size={16} strokeWidth={1.9} /></button>}
          items={doc.history.slice(0, 12).map((h, i) => ({ label: i === 0 ? `${l('Rückgängig', 'Undo')}: ${dateTime(h.at)}` : dateTime(h.at), icon: Undo2, onSelect: () => void undo(h.id) }))} />}
        <Button disabled={!dirty || busy || (text !== null && !!problem)} onClick={() => void save()}>{n > 1 && text === null ? l(`${n} Änderungen speichern`, `Save ${n} changes`) : l('Speichern', 'Save')}</Button>
      </div>
      {problem && <div role="alert" className="mb-4 rounded-tile bg-[rgb(var(--danger-fill)/0.14)] px-4 py-3 text-[13px]"><b className="text-danger">{l('Zeile', 'Line')} {problem.line}:</b> {problem.message}{problem.hint && <span className="block text-dim">{problem.hint}</span>}</div>}
      {view === 'text' ? (
        <div className="h-[calc(var(--vh,100vh)-330px)] min-h-[360px]"><Suspense fallback={<div className="skeleton h-full rounded-card" />}><LazyHost of={CodeEditor} key={`${file}:${doc.hash}`} name={file} value={doc.text} dark={dark} onChange={setText} onSave={() => { if (!problem) void save() }} /></Suspense></div>
      ) : (
        <>
          {doc.entries.length > 12 && <label className="field relative mb-4 flex w-full max-w-sm items-center !rounded-full !px-0"><Search size={14} className="absolute left-3.5 text-muted" /><input value={filter} onChange={(e) => setFilter(e.target.value)} placeholder={l('In dieser Datei suchen', 'Search this file')} aria-label={l('In dieser Datei suchen', 'Search this file')} className="field-bare h-full w-full bg-transparent pl-9 pr-4 outline-none" /></label>}
          {groups.length === 0 && <div className="empty px-6 py-10 text-center text-[13px] text-muted">{filter ? l('Dazu gibt es hier nichts.', 'Nothing matches.') : l('Diese Datei hat keine einzelnen Werte. Nutze die Textansicht.', 'This file has no single values. Use the text view.')}</div>}
          {groups.map((g) => (
            <section key={g.key} className="mb-5">
              {g.title && <h2 className="mb-2 px-1 text-[13px] font-semibold text-dim">{g.title}</h2>}
              <div className="card divide-y divide-line/[0.06] px-5 py-1">
                {g.entries.map((e) => {
                  const k = e.path.join('\u0000'), cur = edits[k]?.value ?? e.value, name = nice(e.path.at(-1) ?? '')
                  return (
                    <div key={k} data-key={e.path.join('.')} className={clsx('flex flex-wrap items-center justify-between gap-x-6 gap-y-2 py-3', jump === e.path.join('.') && '-mx-3 rounded-[12px] bg-accent/[0.1] px-3')}>
                      <div className="min-w-0 max-w-[440px] flex-1 basis-56"><div className="text-[13.5px] font-medium">{name}{k in edits && <span className="ml-2 text-[11.5px] font-semibold text-warn">{l('geändert', 'changed')}</span>}</div>
                        <div className="truncate font-mono text-[11.5px] text-muted" title={e.path.join('.')}>{e.path.join('.')}</div>
                        {e.comment && <div className="mt-1 line-clamp-4 select-text whitespace-pre-line text-[12.5px] leading-snug text-muted">{e.comment}</div>}</div>
                      <Field e={e} value={cur} label={name} onChange={(v) => setEdits((o) => { const x = { ...o }; if (sameValue(v, e.value)) delete x[k]; else x[k] = { path: e.path, value: v }; return x })} />
                    </div>
                  )
                })}
              </div>
            </section>
          ))}
          {doc.more && <p className="px-1 text-[12.5px] text-muted">{l('Die Datei hat noch mehr Werte. Du siehst sie in der Textansicht.', 'The file has more values. You find them in the text view.')}</p>}
        </>
      )}
    </div>
  )
}

/** Einstellungen von Plugins und Mods als Formular statt als Textdatei. */
export function ConfigsTab({ server }: { server: ServerView }) {
  const l = useDuo()
  const [open, setOpen] = useState<{ file: string; jump?: string } | null>(null)
  const [query, setQuery] = useState('')
  const [hits, setHits] = useState<ConfigHit[] | null>(null)
  const q = useLoad(() => invoke('configs.list', server.id), [server.id], l('Einstellungsdateien laden', 'Loading settings files'))
  useEffect(() => {
    const s = query.trim()
    if (s.length < 2) { setHits(null); return }
    let live = true
    const h = setTimeout(() => { void invoke('configs.search', { id: server.id, query: s }).then((r) => { if (live) setHits(r) }).catch(() => { if (live) setHits([]) }) }, 250)
    return () => { live = false; clearTimeout(h) }
  }, [query, server.id])
  const groups = useMemo(() => { const m = new Map<string, ConfigFile[]>(); for (const f of q.data?.files ?? []) m.set(f.group, [...(m.get(f.group) ?? []), f]); return [...m] }, [q.data])
  if (open) return <Editor key={open.file} server={server} file={open.file} jump={open.jump} onBack={() => { setOpen(null); q.reload() }} />
  if (q.status !== 'ready') return <LoadState q={q} />
  const row = 'no-drag flex w-full items-center gap-3 rounded-[13px] px-3 py-2.5 text-left hover:bg-line/[0.05]'
  return (
    <div className="max-w-[900px]" data-configs>
      {groups.length === 0 ? <Empty icon={SlidersHorizontal} title={l('Noch keine Einstellungen', 'No settings yet')}>{l(extensionKind(server.loader) ? 'Starte den Server einmal. Plugins und Mods legen ihre Einstellungen beim ersten Start an.' : 'Starte den Server einmal, dann legt er seine Einstellungen an.', 'Start the server once. Settings files are created on first start.')}</Empty> : <>
        <label className="field relative mb-4 flex !h-10 items-center !rounded-full !px-0"><Search size={15} className="absolute left-4 text-muted" strokeWidth={1.9} /><input value={query} onChange={(e) => setQuery(e.target.value)} placeholder={l('In allen Einstellungen suchen', 'Search all settings')} aria-label={l('In allen Einstellungen suchen', 'Search all settings')} className="field-bare h-full w-full bg-transparent pl-10 pr-4 text-[13.5px] outline-none" /></label>
        {hits ? (hits.length === 0 ? <div className="empty px-6 py-10 text-center text-[13px] text-muted">{l('Dazu gibt es keine Einstellung.', 'No setting matches.')}</div>
          : <ul className="card px-2 py-2">{hits.map((h) => <li key={`${h.path}:${h.key.join('.')}`}><button type="button" className={row} title={h.path} onClick={() => setOpen({ file: h.path, jump: h.key.join('.') })}><span className="min-w-0 flex-1"><span className="block truncate text-[13.5px] font-medium">{nice(h.key.at(-1) ?? '')}</span><span className="block truncate font-mono text-[11.5px] text-muted">{h.path} · {h.key.join('.')}</span></span><span className="max-w-[180px] truncate font-mono text-[12.5px] text-dim">{show(h.value)}</span></button></li>)}</ul>)
          : groups.map(([g, files]) => <section key={g} className="mb-5"><h2 className="mb-2 px-1 text-[13px] font-semibold text-dim">{g}</h2><ul className="card px-2 py-2">{files.map((f) => <li key={f.path}><button type="button" className={row} title={f.path} data-config-file={f.path} onClick={() => setOpen({ file: f.path })}><FileCog size={17} strokeWidth={1.7} className="shrink-0 text-accent" /><span className="min-w-0 flex-1"><span className="block truncate text-[13.5px] font-medium">{f.path.split('/').at(-1)}</span><span className="block truncate text-[12px] text-muted">{dateTime(f.modified)} · {fileSize(f.size)}</span></span></button></li>)}</ul></section>)}
        {q.data?.more && !hits && <p className="px-1 text-[12.5px] text-muted">{l('Es gibt noch mehr Dateien. Du findest sie unter „Dateien“.', 'There are more files. You find them under Files.')}</p>}
      </>}
    </div>
  )
}
