import clsx from 'clsx'
import { motion } from 'framer-motion'
import { ArrowUpCircle, Search, Trash2, UploadCloud } from 'lucide-react'
import { useCallback, useEffect, useRef, useState } from 'react'
import { extensionKind, type InstalledMod, type ModHit, type ModSource, type ModUpdate, type ServerView } from '@trm/core'
import { Button, Segmented, Switch } from './ui'
import { act } from '../lib/act'
import { invoke, pathForFile } from '../lib/bridge'
import { useT } from '../lib/i18n'
import { LoadState } from './LoadState'
import { ShieldBadge } from './ShieldBadge'
import { useLoad } from '../lib/load'
import { useStore } from '../lib/store'

const HANGAR_LOADERS = ['paper', 'purpur', 'folia', 'spigot', 'velocity', 'waterfall', 'bungeecord']

export function ModsTab({ server }: { server: ServerView }) {
  const t = useT()
  const notify = useStore((s) => s.notify)
  const kind = extensionKind(server.loader) ?? 'mod'
  const [updates, setUpdates] = useState<ModUpdate[] | null>(null)
  const [source, setSource] = useState<ModSource>('modrinth')
  const [query, setQuery] = useState('')
  const [hits, setHits] = useState<ModHit[]>([])
  const [total, setTotal] = useState(0)
  const [loading, setLoading] = useState(false)
  const [busy, setBusy] = useState<string | null>(null)
  const [warnings, setWarnings] = useState<string[]>([])
  const [drag, setDrag] = useState(false)
  const reqId = useRef(0)

  const sources: { value: ModSource; label: string }[] = [
    { value: 'modrinth', label: 'Modrinth' },
    { value: 'curseforge', label: 'CurseForge' },
    ...(HANGAR_LOADERS.includes(server.loader) ? [{ value: 'hangar' as const, label: 'Hangar' }] : []),
  ]

  const tick = useStore((x) => x.sftpTick)
  const sec = useLoad(() => invoke('security.list', { serverId: server.id }), [server.id, tick], 'Sicherheitscheck laden')
  const verdictOf = (file: string) => sec.data?.find((v) => v.file === file)
  const qi = useLoad(() => invoke('mods.installed', server.id), [server.id, tick], 'Installierte Mods laden')
  const installed: InstalledMod[] = qi.data ?? []
  const refresh = () => qi.reload()

  const search = useCallback(async (offset: number) => {
    const id = ++reqId.current
    setLoading(true)
    const r = await act(() => invoke('mods.search', { source, serverId: server.id, kind, query, offset }))
    if (id !== reqId.current) return
    setLoading(false)
    if (!r) return setHits([])
    setTotal(r.total)
    setHits((h) => (offset === 0 ? r.hits : [...h, ...r.hits]))
  }, [source, server.id, kind, query])

  // Entprellte Suche
  useEffect(() => {
    const h = setTimeout(() => void search(0), 350)
    return () => clearTimeout(h)
  }, [search])

  const report = (r: { installed: unknown[]; warnings: string[] }) => {
    if (r.installed.length) notify(t('mods.done', { n: r.installed.length }))
    setWarnings(r.warnings)
  }

  const install = async (hit: ModHit) => {
    setBusy(hit.id)
    const r = await act(() => invoke('mods.install', { id: server.id, source: hit.source, projectId: hit.id }))
    setBusy(null)
    if (r) { report(r); void refresh() }
  }

  const onDrop = async (e: React.DragEvent) => {
    e.preventDefault()
    setDrag(false)
    const paths = [...e.dataTransfer.files].map((f) => pathForFile(f)).filter((p): p is string => !!p)
    if (!paths.length) return
    const r = await act(() => invoke('mods.addFiles', { id: server.id, paths }))
    if (r) { report(r); void refresh() }
  }

  const checkUpdates = async () => {
    const u = await act(() => invoke('mods.checkUpdates', server.id))
    if (u) { setUpdates(u); if (!u.length) notify(t('mods.noUpdates')) }
  }
  const doUpdate = async (file: string) => {
    setBusy(file)
    await act(() => invoke('mods.update', { id: server.id, file }))
    setBusy(null)
    setUpdates((u) => u?.filter((x) => x.file !== file) ?? null)
    void refresh()
  }

  const installedIds = new Set(installed.map((i) => i.projectId).filter(Boolean))
  const icon = (url?: string, title = '') => url ? <img src={url} alt="" loading="lazy" className="h-12 w-12 shrink-0 rounded-[10px] bg-raised object-cover" /> : (
    <span className="grid h-12 w-12 shrink-0 place-items-center rounded-[10px] bg-gradient-to-br from-accent/30 to-raised font-display text-[16px] font-semibold text-fg/80" aria-hidden>{title.slice(0, 1).toUpperCase()}</span>
  )
  const updCount = updates?.length ?? 0

  return (
    <div
      className={clsx('relative grid items-start gap-5 rounded-card transition-colors lg:grid-cols-[1fr_340px]', drag && 'bg-accent/5 ring-2 ring-accent/60')}
      onDragOver={(e) => { e.preventDefault(); setDrag(true) }}
      onDragLeave={(e) => { if (e.currentTarget === e.target) setDrag(false) }}
      onDrop={onDrop}
    >
      {drag && <div className="pointer-events-none absolute inset-0 z-10 grid place-items-center rounded-card bg-bg/70 text-[14px] font-medium"><span className="flex items-center gap-2"><UploadCloud size={18} />{t('mods.drop')}</span></div>}

      <section className="min-w-0">
        {warnings.length > 0 && (
          <div role="status" className="mb-4 rounded-card bg-warn/10 p-4 text-[13px]">
            <div className="mb-1 flex items-center justify-between font-semibold text-warn">{t('mods.warnings')}<button onClick={() => setWarnings([])} className="no-drag text-[12px] font-normal text-muted hover:text-fg">×</button></div>
            <ul className="space-y-1">{warnings.map((w, i) => <li key={i}>{w}</li>)}</ul>
          </div>
        )}
        <div className="mb-3 flex flex-wrap items-center gap-2">
          <label className="hairline relative flex h-11 min-w-[220px] flex-1 items-center rounded-card bg-surface">
            <Search size={15} className="absolute left-4 text-muted" strokeWidth={1.75} />
            <input value={query} onChange={(e) => setQuery(e.target.value)} placeholder={t('mods.search')} aria-label={t('mods.search')} className="no-drag h-full w-full select-text bg-transparent pl-11 pr-3 text-[13.5px] outline-none placeholder:text-muted" />
          </label>
          <Segmented id="src" value={source} onChange={(v) => { setSource(v); setHits([]) }} options={sources} />
        </div>
        {source === 'curseforge' && <p className="mb-2 text-[12px] text-muted">{t('mods.cfKey')}</p>}
        <ul className="grid gap-3 md:grid-cols-2">
          {hits.map((h, i) => (
            <li key={`${h.source}:${h.id}`} className="page-in hairline flex gap-3 rounded-card bg-surface p-3.5">
              {icon(h.iconUrl, h.title)}
              <div className="min-w-0 flex-1">
                <div className="flex items-baseline gap-2"><span className="truncate font-display text-[14.5px] font-semibold">{h.title}</span></div>
                <p className="mt-0.5 line-clamp-2 text-[12.5px] leading-snug text-muted">{h.description}</p>
                <span className="mt-1 block font-mono text-[11.5px] tabular-nums text-muted">{Intl.NumberFormat('de-DE', { notation: 'compact' }).format(h.downloads)} {t('mods.downloads')}{h.author ? ` · ${h.author}` : ''}</span>
              </div>
              {installedIds.has(h.id) ? <span className="self-start text-[12.5px] text-accent">{t('mods.installedBadge')}</span> : <Button variant="ghost" className="self-start" disabled={busy === h.id} onClick={() => install(h)}>{busy === h.id ? '…' : t('mods.install')}</Button>}
            </li>
          ))}
        </ul>
        {!loading && hits.length === 0 && <p className="py-8 text-center text-[13px] text-muted">{t('mods.noResults')}</p>}
        {hits.length < total && <div className="mt-4 text-center"><Button variant="ghost" disabled={loading} onClick={() => void search(hits.length)}>{t('mods.more')}</Button></div>}
      </section>

      <aside className="space-y-3 lg:sticky lg:top-0">
        <div className="hairline rounded-card bg-surface p-4">
          <div className="mb-3 flex items-center justify-between gap-2">
            <h3 className="font-display text-[15px] font-semibold">{t('mods.installed')} <span className="font-mono text-[12px] text-muted">({installed.length})</span></h3>
            {updCount > 0 ? <span className="rounded-full border border-[#23402F] bg-[#121C16] px-2.5 py-0.5 text-[11.5px] text-accent">{updCount} Updates</span> : <Button variant="ghost" className="h-8 px-3 text-[12px]" onClick={checkUpdates}><ArrowUpCircle size={13} strokeWidth={1.75} />{t('mods.updates')}</Button>}
          </div>
          {qi.status !== 'ready' ? <LoadState q={qi} /> : installed.length === 0 ? <p className="py-4 text-center text-[13px] text-muted">{t('mods.empty')}</p> : (
            <ul className="space-y-3">
              {installed.map((m) => {
                const upd = updates?.find((u) => u.file === m.file)
                return (
                  <li key={m.file} className={clsx('flex items-center gap-2.5', !m.enabled && 'opacity-55')}>
                    <div className="min-w-0 flex-1">
                      <div className="flex items-center gap-1.5 truncate text-[13.5px] font-medium"><ShieldBadge v={verdictOf(m.file)} />{m.title ?? m.file}</div>
                      <div className="truncate text-[11.5px] text-muted">{m.version ?? ''}{upd ? <span className="text-warn"> · {t('mods.update')} {upd.to}</span> : m.version ? ` · ${t('mods.current')}` : ''}</div>
                    </div>
                    {upd && <Button className="h-7 px-2.5 text-[12px]" disabled={busy === m.file} onClick={() => doUpdate(m.file)}><ArrowUpCircle size={13} /></Button>}
                    <Switch label={m.enabled ? t('mods.disable') : t('mods.enable')} checked={m.enabled} onChange={async (enabled) => { await act(() => invoke('mods.toggle', { id: server.id, file: m.file, enabled })); void refresh() }} />
                    <button aria-label={t('mods.remove')} title={t('mods.remove')} onClick={async () => { await act(() => invoke('mods.remove', { id: server.id, file: m.file })); void refresh() }} className="no-drag grid h-7 w-7 place-items-center rounded-ctl text-muted transition-colors hover:bg-danger/10 hover:text-danger"><Trash2 size={14} strokeWidth={1.75} /></button>
                  </li>
                )
              })}
            </ul>
          )}
          {server.status !== 'stopped' && installed.length > 0 && <p className="mt-3 text-[12px] text-muted">{t('mods.restartHint')}</p>}
        </div>
        <div className="flex flex-col items-center gap-1 rounded-card border border-dashed border-line/15 px-4 py-6 text-center">
          <UploadCloud size={20} className="text-accent" strokeWidth={1.75} />
          <span className="text-[13px] font-medium">{t('mods.drop')}</span>
          <span className="text-[12px] text-muted">{t('mods.dropHint')}</span>
        </div>
      </aside>
    </div>
  )
}
