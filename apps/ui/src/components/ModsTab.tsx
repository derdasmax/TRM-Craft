import clsx from 'clsx'
import { ArrowUpCircle, Ellipsis, FileUp, Loader2, Package, Power, Search, ShieldCheck, ShieldOff, Trash2, UploadCloud } from 'lucide-react'
import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { extensionKind, type InstalledMod, type ModHit, type ModSource, type ModUpdate, type ModVerdict, type ServerView } from '@trm/core'
import { Button, Menu, Segmented, Switch } from './ui'
import { act } from '../lib/act'
import { askConfirm } from '../lib/ask'
import { invoke, pathForFile } from '../lib/bridge'
import { useT } from '../lib/i18n'
import { useLoad } from '../lib/load'
import { useStore } from '../lib/store'
import { FriendsPack } from './FriendsPack'
import { TestServerCard } from './TestServer'
import { LoadState } from './LoadState'
import { ShieldBadge, VERDICT } from './ShieldBadge'

const HANGAR_LOADERS = ['paper', 'purpur', 'folia', 'spigot', 'velocity', 'waterfall', 'bungeecord']
type View = 'all' | 'installed' | 'updates' | 'packs'
/** So viele Zeilen baut die Liste auf einmal auf. Bei 200 Mods kommt der Rest beim Scrollen dazu. */
const STEP = 40

function Icon({ url, title }: { url?: string; title: string }) {
  const [bad, setBad] = useState(false)
  if (url && !bad) return <img src={url} alt="" loading="lazy" width={44} height={44} onError={() => setBad(true)} className="h-11 w-11 shrink-0 rounded-[12px] bg-raised object-cover" />
  return <span className="grid h-11 w-11 shrink-0 place-items-center rounded-[12px] bg-line/[0.09] text-[16px] font-bold text-dim" aria-hidden>{title.slice(0, 1).toUpperCase()}</span>
}

/** Baut lange Listen stückweise auf: Der Rest kommt, sobald das Ende in die Nähe rückt. */
function useSteps(total: number, key: string) {
  const [n, setN] = useState(STEP)
  const end = useRef<HTMLLIElement>(null)
  useEffect(() => { setN(STEP) }, [key])
  useEffect(() => {
    if (n >= total) return
    if (!end.current || typeof IntersectionObserver === 'undefined') { setN(total); return }
    const io = new IntersectionObserver(([e]) => { if (e?.isIntersecting) setN((x) => x + STEP) }, { rootMargin: '600px' })
    io.observe(end.current)
    return () => io.disconnect()
  }, [n, total])
  return { n, end }
}

export function ModsTab({ server }: { server: ServerView }) {
  const t = useT()
  const notify = useStore((s) => s.notify)
  const setPage = useStore((s) => s.setPage)
  const setPack = useStore((s) => s.setPack)
  const lang = useStore((s) => s.settings.language)
  const kind = extensionKind(server.loader) ?? 'mod'
  const [view, setView] = useState<View>('all')
  const [updates, setUpdates] = useState<ModUpdate[] | null>(null)
  const [checking, setChecking] = useState(false)
  const [source, setSource] = useState<ModSource>('modrinth')
  const [query, setQuery] = useState('')
  const [hits, setHits] = useState<ModHit[]>([])
  const [total, setTotal] = useState(0)
  const [loading, setLoading] = useState(true)
  const [busy, setBusy] = useState<string | null>(null)
  const [scanning, setScanning] = useState(false)
  const [warnings, setWarnings] = useState<string[]>([])
  const [drag, setDrag] = useState(false)
  const depth = useRef(0)
  const reqId = useRef(0)

  const sources: { value: ModSource; label: string }[] = [
    { value: 'modrinth', label: 'Modrinth' },
    { value: 'curseforge', label: 'CurseForge' },
    ...(HANGAR_LOADERS.includes(server.loader) ? [{ value: 'hangar' as const, label: 'Hangar' }] : []),
  ]

  const tick = useStore((x) => x.sftpTick)
  const sec = useLoad(() => invoke('security.list', { serverId: server.id }), [server.id, tick], 'Sicherheitscheck laden')
  const qi = useLoad(() => invoke('mods.installed', server.id), [server.id, tick], 'Installierte Mods laden')
  const verdicts = useMemo(() => new Map((sec.data ?? []).map((v) => [v.file, v])), [sec.data])
  const installed: InstalledMod[] = useMemo(() => qi.data ?? [], [qi.data])
  const updateOf = useMemo(() => new Map((updates ?? []).map((u) => [u.file, u])), [updates])
  const quarantined = (sec.data ?? []).filter((v) => v.quarantined)
  const refresh = () => { qi.reload(); sec.reload() }

  const search = useCallback(async (offset: number) => {
    const id = ++reqId.current
    setLoading(true)
    const r = await act(() => invoke('mods.search', { source, serverId: server.id, kind: view === 'packs' ? 'modpack' : kind, query, offset }))
    if (id !== reqId.current) return
    setLoading(false)
    if (!r) { setHits([]); setTotal(0); return }
    setTotal(r.total)
    setHits((h) => (offset === 0 ? r.hits : [...h, ...r.hits]))
  }, [source, server.id, kind, query, view])
  const online = view === 'all' || view === 'packs'
  useEffect(() => {
    if (!online) return
    const latest = reqId
    const h = setTimeout(() => void search(0), query ? 300 : 0)
    return () => { clearTimeout(h); latest.current++ }
  }, [search, online, query])

  const report = (r: { installed: unknown[]; warnings: string[] }) => {
    if (r.installed.length) notify(t('mods.done', { n: r.installed.length }))
    setWarnings(r.warnings)
  }
  const install = async (hit: ModHit) => {
    setBusy(hit.id)
    const r = await act(() => invoke('mods.install', { id: server.id, source: hit.source, projectId: hit.id }))
    setBusy(null)
    if (r) { report(r); refresh() }
  }
  const addFiles = async (paths: string[]) => {
    if (!paths.length) return
    const r = await act(() => invoke('mods.addFiles', { id: server.id, paths }))
    if (r) { report(r); refresh() }
  }
  const pick = async () => {
    const p = await act(() => invoke('dialog.open', { filters: [{ name: 'Mods', extensions: ['jar', 'zip', 'mrpack'] }] }))
    if (p) await addFiles([p])
  }
  const checkUpdates = async () => {
    setChecking(true)
    const u = await act(() => invoke('mods.checkUpdates', server.id))
    setChecking(false)
    if (u) { setUpdates(u); if (u.length) setView('updates'); else notify(t('mods.noUpdates')) }
  }
  const doUpdate = async (file: string) => {
    setBusy(file)
    const ok = await act(async () => { await invoke('mods.update', { id: server.id, file }); return true })
    setBusy(null)
    if (ok) setUpdates((u) => u?.filter((x) => x.file !== file) ?? null)
    refresh()
    return ok
  }
  const updateAll = async () => { for (const u of updates ?? []) if (!(await doUpdate(u.file))) break }
  const remove = async (m: InstalledMod) => {
    if (!(await askConfirm(t('mods.remove.ask', { n: m.title ?? m.file }), { confirm: t('mods.remove'), danger: true }))) return
    await act(() => invoke('mods.remove', { id: server.id, file: m.file }))
    refresh()
  }
  const toggle = async (m: InstalledMod, enabled: boolean) => { await act(() => invoke('mods.toggle', { id: server.id, file: m.file, enabled })); refresh() }
  const release = async (v: ModVerdict) => {
    if (!(await askConfirm(t('sec.release.ask', { n: v.file }), { confirm: t('sec.release'), danger: true }))) return
    await act(() => invoke('security.release', { serverId: server.id, file: v.file }))
    refresh()
  }
  const scan = async () => {
    setScanning(true)
    const r = await act(() => invoke('security.scan', { serverId: server.id }))
    setScanning(false)
    if (!r) return
    sec.reload()
    const red = r.filter((x) => x.verdict === 'red').length
    notify(red ? t('sec.found', { n: red }) : t('sec.clean', { n: r.length }))
  }

  const q = query.trim().toLowerCase()
  const mine = installed.filter((m) => (view === 'updates' ? updateOf.has(m.file) : true) && (!q || `${m.title ?? ''} ${m.file}`.toLowerCase().includes(q)))
  const steps = useSteps(mine.length, `${view}:${q}`)
  const ids = useMemo(() => new Set(installed.map((i) => i.projectId).filter(Boolean)), [installed])
  const count = (k: ModVerdict['verdict']) => (sec.data ?? []).filter((v) => v.verdict === k && !v.quarantined).length
  const nUpd = updates?.length ?? 0
  const spin = <Loader2 size={14} className="animate-spin" strokeWidth={2} />

  return (
    <div
      className="relative"
      data-mods
      onDragEnter={(e) => { if (!e.dataTransfer.types.includes('Files')) return; e.preventDefault(); depth.current++; setDrag(true) }}
      onDragOver={(e) => e.preventDefault()}
      onDragLeave={() => { depth.current = Math.max(0, depth.current - 1); if (!depth.current) setDrag(false) }}
      onDrop={(e) => { e.preventDefault(); depth.current = 0; setDrag(false); void addFiles([...e.dataTransfer.files].map((f) => pathForFile(f)).filter((p): p is string => !!p)) }}
    >
      {drag && <div className="pointer-events-none absolute -inset-2 z-20 grid place-items-center rounded-[24px] border-2 border-dashed border-accent/60 bg-[rgb(var(--bg)/0.85)] text-[15px] font-semibold"><span className="flex items-center gap-2.5"><UploadCloud size={20} className="text-accent" />{t('mods.drop')}</span></div>}
      <div className="mb-4 flex flex-wrap items-center gap-2.5">
        <label className="field relative flex !h-10 min-w-[210px] flex-1 items-center !rounded-full !px-0">
          <Search size={15} className="absolute left-4 text-muted" strokeWidth={1.9} />
          <input value={query} onChange={(e) => setQuery(e.target.value)} placeholder={t('mods.search')} aria-label={t('mods.search')} className="field-bare h-full w-full bg-transparent pl-10 pr-4 text-[13.5px] outline-none" />
        </label>
        <Segmented id="modview" label={t('mods.view')} value={view} onChange={(v) => { setView(v); setHits([]) }} options={[{ value: 'all', label: t('con.all') }, { value: 'installed', label: t('mods.installed'), count: installed.length }, { value: 'updates', label: 'Updates', count: nUpd }, ...(kind === 'mod' ? [{ value: 'packs' as const, label: 'Modpacks' }] : [])]} />
      </div>
      {warnings.length > 0 && (
        <div role="status" className="mb-4 rounded-tile bg-warn/10 px-4 py-3 text-[13px]">
          <div className="mb-1 flex items-center justify-between font-semibold text-warn">{t('mods.warnings')}<Button size="sm" variant="plain" onClick={() => setWarnings([])}>{t('win.close')}</Button></div>
          <ul className="space-y-1 text-dim">{warnings.map((w, i) => <li key={i}>{w}</li>)}</ul>
        </div>
      )}
      <div className="grid grid-cols-12 items-start gap-4">
        <section className="card col-span-12 min-w-0 px-2 py-2 c-md:col-span-8" data-mod-list={view}>
          {online && <div className="flex flex-wrap items-center justify-between gap-2 px-2.5 pb-2 pt-1.5"><span className="t-label">{view === 'packs' ? t('mods.packs.hint') : source === 'curseforge' ? t('mods.cfKey') : t('mods.source')}</span>{view === 'all' && <Segmented id="src" label={t('mods.source')} value={source} onChange={(v) => { setSource(v); setHits([]) }} options={sources} />}</div>}
          {online ? (
            <>
              <ul>
                {hits.map((h) => (
                  <li key={`${h.source}:${h.id}`} className="flex items-center gap-3.5 rounded-[15px] px-2.5 py-2.5 hover:bg-line/[0.04]">
                    <Icon url={h.iconUrl} title={h.title} />
                    <div className="min-w-0 flex-1">
                      <div className="truncate text-[14px] font-semibold">{h.title}</div>
                      <p className="line-clamp-1 text-[12.5px] text-muted">{h.description}</p>
                      <span className="mt-0.5 block text-[12px] tabular-nums text-quiet">{Intl.NumberFormat(lang === 'de' ? 'de-DE' : 'en-GB', { notation: 'compact' }).format(h.downloads)} {t('mods.downloads')}{h.author ? ` · ${h.author}` : ''}</span>
                    </div>
                    {view === 'packs' ? <Button variant="ghost" size="sm" className="!h-8 !px-3.5" onClick={() => setPack(true)}>{t('mods.pack.new')}</Button>
                      : ids.has(h.id) ? <span className="text-[12.5px] font-medium text-accent">{t('mods.installedBadge')}</span>
                      : <Button size="sm" className="!h-8 !px-3.5" disabled={busy !== null} onClick={() => void install(h)}>{busy === h.id && spin}{t('mods.install')}</Button>}
                  </li>
                ))}
              </ul>
              {loading && hits.length === 0 && <div className="space-y-2 p-2">{[0, 1, 2, 3].map((i) => <div key={i} className="skeleton h-14 rounded-[14px]" />)}</div>}
              {!loading && hits.length === 0 && <p className="py-12 text-center text-[13px] text-muted">{t('mods.noResults')}</p>}
              {hits.length > 0 && hits.length < total && <div className="py-3 text-center"><Button variant="ghost" disabled={loading} onClick={() => void search(hits.length)}>{loading && spin}{t('mods.more')}</Button></div>}
            </>
          ) : qi.status !== 'ready' ? <div className="p-2"><LoadState q={qi} /></div> : mine.length === 0 ? <div className="grid place-items-center px-6 py-14 text-center text-[13px] text-muted"><Package size={24} strokeWidth={1.5} className="mb-3 opacity-70" />{q ? t('mods.noResults') : t(view === 'updates' ? (updates ? 'mods.noUpdates' : 'mods.upd.unchecked') : 'mods.empty')}{view === 'updates' && !updates && <Button variant="ghost" className="mt-4" disabled={checking} onClick={() => void checkUpdates()}>{checking && spin}{t('mods.updates')}</Button>}</div> : (
            <>
              {view === 'updates' && nUpd > 1 && <div className="flex justify-end px-2.5 pb-1 pt-1.5"><Button size="sm" className="!h-8 !px-3.5" disabled={busy !== null} onClick={() => void updateAll()}>{t('uc.all')}</Button></div>}
              <ul>
                {mine.slice(0, steps.n).map((m) => {
                  const upd = updateOf.get(m.file)
                  return (
                    <li key={m.file} className="flex items-center gap-3.5 rounded-[15px] px-2.5 py-2.5 hover:bg-line/[0.04]" data-mod={m.file}>
                      <div className={clsx('flex min-w-0 flex-1 items-center gap-3.5', !m.enabled && 'opacity-55')}>
                        <Icon url={m.iconUrl} title={m.title ?? m.file} />
                        <div className="min-w-0 flex-1">
                          <div className="flex items-center gap-1.5"><span className="truncate text-[14px] font-semibold">{m.title ?? m.file}</span><ShieldBadge v={verdicts.get(m.file)} /></div>
                          <div className="truncate text-[12.5px] text-muted">{m.version ?? m.file}{upd ? <span className="text-warn"> → {upd.to}</span> : null}{!m.enabled && ` · ${t('mods.off')}`}</div>
                        </div>
                      </div>
                      {upd && <Button size="sm" className="!h-8 !px-3.5" disabled={busy !== null} onClick={() => void doUpdate(m.file)}>{busy === m.file && spin}{t('mods.update')}</Button>}
                      <Switch label={`${m.title ?? m.file}: ${t(m.enabled ? 'mods.disable' : 'mods.enable')}`} checked={m.enabled} onChange={(v) => void toggle(m, v)} />
                      <Menu label={`${t('ov.more')}: ${m.title ?? m.file}`} width={190} trigger={(p) => <button type="button" {...p} className="press no-drag grid h-8 w-8 place-items-center rounded-full text-muted hover:bg-line/10 hover:text-fg"><Ellipsis size={17} strokeWidth={2} /></button>} items={[
                        { label: t(m.enabled ? 'mods.disable' : 'mods.enable'), icon: Power, onSelect: () => void toggle(m, !m.enabled) },
                        { label: t('mods.remove'), icon: Trash2, danger: true, onSelect: () => void remove(m) },
                      ]} />
                    </li>
                  )
                })}
                {steps.n < mine.length && <li ref={steps.end} className="skeleton mx-2 h-14 rounded-[14px]" />}
              </ul>
            </>
          )}
        </section>
        <aside className="col-span-12 grid min-w-0 content-start gap-4 c-sm:grid-cols-2 c-md:col-span-4 c-md:grid-cols-1">
          <FriendsPack server={server} />
          <TestServerCard server={server} />
          <div className="card px-5 py-4" data-mod-security>
            <h2 className="text-[14px] font-semibold">{t('nav.security')}</h2>
            <ul className="mt-2.5 space-y-2 text-[13px]">{(['green', 'yellow', 'red'] as const).map((k) => { const V = VERDICT[k]; return <li key={k} className="flex items-center gap-2.5"><V.icon size={16} strokeWidth={1.9} className={V.tone} /><span className="flex-1 text-dim">{t(`sec.${k}`)}</span><span className="font-semibold tabular-nums">{count(k)}</span></li> })}</ul>
            {quarantined.length > 0 && <div className="mt-3 rounded-[12px] bg-[rgb(var(--danger-fill)/0.14)] p-3 text-[12.5px]"><div className="mb-1.5 font-semibold text-danger">{t('sec.quarantine')}</div><ul className="space-y-1.5">{quarantined.map((v) => <li key={v.file} className="flex items-center gap-2"><ShieldOff size={14} className="shrink-0 text-danger" /><span className="min-w-0 flex-1 truncate" title={v.summary}>{v.file}</span><button onClick={() => void release(v)} className="no-drag font-medium text-danger hover:underline">{t('sec.release')}</button></li>)}</ul></div>}
            <Button variant="ghost" className="mt-3.5 w-full" disabled={scanning} onClick={() => void scan()}>{scanning ? spin : <ShieldCheck size={14} strokeWidth={2} />}{t(scanning ? 'sec.scanning' : 'sec.scan')}</Button>
            <button onClick={() => { useStore.setState({ selected: server.id }); setPage('security') }} className="no-drag mt-2.5 w-full text-center text-[12.5px] font-medium text-muted hover:text-fg">{t('sec.details')}</button>
          </div>
          <div className="space-y-4">
            <button onClick={() => void pick()} className="press no-drag flex w-full flex-col items-center gap-1 rounded-card border border-dashed border-line/20 px-4 py-6 text-center hover:border-accent/50 hover:bg-accent/[0.04]" data-dropzone>
              <FileUp size={20} className="mb-1 text-accent" strokeWidth={1.8} />
              <span className="text-[13.5px] font-semibold">{t('mods.drop')}</span>
              <span className="text-[12.5px] leading-snug text-muted">{t('mods.dropHint')}</span>
            </button>
            {view !== 'updates' && installed.length > 0 && <Button variant="ghost" className="w-full" disabled={checking} onClick={() => void checkUpdates()}>{checking ? spin : <ArrowUpCircle size={14} strokeWidth={2} />}{t('mods.updates')}</Button>}
            {server.status !== 'stopped' && installed.length > 0 && <p className="px-1 text-[12px] leading-snug text-muted">{t('mods.restartHint')}</p>}
          </div>
        </aside>
      </div>
    </div>
  )
}
