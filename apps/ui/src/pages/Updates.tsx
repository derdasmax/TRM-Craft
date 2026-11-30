import { AnimatePresence, motion, useReducedMotion } from 'framer-motion'
import { ArrowUpCircle, Check, Coffee, Download, History, Loader2, Moon, RefreshCw, Server, ShieldCheck, Wrench, XCircle } from 'lucide-react'
import { useCallback, useEffect, useMemo, useState } from 'react'
import clsx from 'clsx'
import type { ModUpdate, ReleaseInfo, ServerView, SoftwareStatus } from '@trm/core'
import { Button, Row, Section, Segmented, Switch } from '../components/ui'
import { Aurora, Changelog, Emblem, VersionFlow } from '../components/UpdateDialog'
import { act } from '../lib/act'
import { invoke } from '../lib/bridge'
import { useT, type Key } from '../lib/i18n'
import { supportsMods } from '../lib/ext'
import { useStore } from '../lib/store'

const EASE = [0.23, 1, 0.32, 1] as const
type ItemState = 'idle' | 'running' | 'done' | 'error'

/** Schritte eines App-Updates. Der aktive Schritt folgt der Phase des Updaters. */
function AppSteps({ phase }: { phase: string }) {
  const t = useT()
  const labels: Key[] = ['uc.step.download', 'uc.step.verify', 'uc.step.stop', 'uc.step.install', 'uc.step.restart']
  const index = phase === 'available' ? -1 : phase === 'downloading' ? 0 : phase === 'ready' ? 2 : phase === 'countdown' ? 2 : phase === 'installing' ? 3 : -1
  return (
    <ol className="mt-5 grid grid-cols-5 gap-2" aria-label={t('uc.steps')}>
      {labels.map((k, i) => {
        const done = i < index
        const active = i === index
        return (
          <li key={k} className="flex flex-col gap-1.5" aria-current={active ? 'step' : undefined}>
            <span className="h-1 overflow-hidden rounded-full bg-line/10"><motion.span className="block h-full origin-left bg-accent" initial={false} animate={{ scaleX: done ? 1 : active ? 0.55 : 0 }} transition={{ duration: 0.5, ease: EASE }} /></span>
            <span className={clsx('flex items-center gap-1.5 text-[11.5px]', done || active ? 'text-fg' : 'text-muted')}>
              {done ? <Check size={12} className="text-accent" strokeWidth={3} /> : active ? <Loader2 size={12} className="animate-spin text-accent" /> : <span className="h-3 w-3 rounded-full border border-line/20" />}
              {t(k)}
            </span>
          </li>
        )
      })}
    </ol>
  )
}

function StateIcon({ s }: { s: ItemState }) {
  if (s === 'running') return <Loader2 size={15} className="animate-spin text-accent" />
  if (s === 'done') return <Check size={15} className="text-accent" strokeWidth={3} />
  if (s === 'error') return <XCircle size={15} className="text-danger" />
  return null
}

function ItemRow({ icon: I, title, sub, badge, action, state, error }: { icon: typeof Server; title: string; sub?: string; badge?: { text: string; tone: 'ok' | 'new' }; action?: React.ReactNode; state: ItemState; error?: string }) {
  return (
    <motion.li layout initial={{ opacity: 0, y: 6 }} animate={{ opacity: 1, y: 0 }} className="flex items-center gap-3 py-3">
      <span className="grid h-9 w-9 shrink-0 place-items-center rounded-ctl bg-raised/70 text-dim"><I size={16} strokeWidth={1.75} /></span>
      <div className="min-w-0 flex-1">
        <div className="truncate text-[13.5px] font-medium">{title}</div>
        {(sub || error) && <div className={clsx('truncate text-[12px]', error ? 'text-danger' : 'text-muted')}>{error ?? sub}</div>}
      </div>
      <StateIcon s={state} />
      {badge && <span className={clsx('rounded-full px-2.5 py-0.5 text-[11.5px]', badge.tone === 'new' ? 'border border-[#23402F] bg-[#121C16] text-accent' : 'text-muted')}>{badge.text}</span>}
      {action}
    </motion.li>
  )
}

export function UpdatesPage() {
  const t = useT()
  const still = !!useReducedMotion()
  const u = useStore((s) => s.updater)
  const settings = useStore((s) => s.settings.updates)
  const update = useStore((s) => s.update)
  const notify = useStore((s) => s.notify)
  const servers = Object.values(useStore((s) => s.servers)).sort((a, b) => a.createdAt.localeCompare(b.createdAt))
  const [releases, setReleases] = useState<ReleaseInfo[] | null>(null)
  const [relError, setRelError] = useState(false)
  const [sw, setSw] = useState<Record<string, SoftwareStatus>>({})
  const [mods, setMods] = useState<Record<string, ModUpdate[]>>({})
  const [java, setJava] = useState<{ major: number; path: string }[]>([])
  const [state, setState] = useState<Record<string, ItemState>>({})
  const [errors, setErrors] = useState<Record<string, string>>({})
  const [scanning, setScanning] = useState(false)
  const [open, setOpen] = useState<string | null>(null)

  const setS = (k: string, v: ItemState, e?: string) => { setState((p) => ({ ...p, [k]: v })); setErrors((p) => { const { [k]: _, ...rest } = p; return e ? { ...rest, [k]: e } : rest }) }

  const scan = useCallback(async () => {
    setScanning(true)
    void invoke('updater.check').catch(() => {})
    invoke('updater.releases').then((r) => { setReleases(r); setRelError(false) }).catch(() => setRelError(true))
    invoke('java.list').then(setJava).catch(() => {})
    await Promise.all(servers.map(async (s) => {
      invoke('servers.softwareStatus', s.id).then((r) => setSw((p) => ({ ...p, [s.id]: r }))).catch(() => {})
      if (supportsMods(s)) invoke('mods.checkUpdates', s.id).then((r) => setMods((p) => ({ ...p, [s.id]: r }))).catch(() => {})
    }))
    setScanning(false)
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [servers.map((s) => s.id).join(',')])
  useEffect(() => { void scan() }, [scan])

  const appPending = u?.phase === 'available' || u?.phase === 'ready' || u?.phase === 'downloading'
  const tasks = useMemo(() => {
    const list: { key: string; run: () => Promise<unknown> }[] = []
    for (const s of servers) {
      if (sw[s.id]?.available) list.push({ key: `sw:${s.id}`, run: () => invoke('servers.updateSoftware', s.id) })
      for (const m of mods[s.id] ?? []) list.push({ key: `mod:${s.id}:${m.file}`, run: () => invoke('mods.update', { id: s.id, file: m.file }) })
    }
    return list
  }, [servers, sw, mods])

  const runTask = async (key: string, fn: () => Promise<unknown>) => {
    setS(key, 'running')
    try { await fn(); setS(key, 'done') } catch (e) { setS(key, 'error', (e instanceof Error ? e.message : String(e)).replace(/^Error invoking remote method '[^']+': (Error: )?/, '')) }
  }
  const updateAll = async () => {
    for (const task of tasks) await runTask(task.key, task.run)
    if (appPending && u?.phase === 'available') await invoke('updater.download').catch(() => {})
    void scan()
  }

  const stopped = (s: ServerView) => s.status === 'stopped' || s.status === 'crashed'
  const phase = u?.phase ?? 'idle'
  const heroAction = phase === 'available'
    ? <Button onClick={() => act(() => invoke('updater.download'))}><Download size={15} />{t('upd.dialog.now')}</Button>
    : phase === 'ready' ? <Button onClick={() => act(() => invoke('updater.installNow'))}><RefreshCw size={15} />{t('upd.dialog.restart')}</Button>
    : phase === 'downloading' ? <span className="font-mono text-[13px] tabular-nums text-accent">{Math.round(u?.percent ?? 0)} %</span>
    : <Button variant="ghost" disabled={phase === 'checking'} onClick={() => invoke('updater.check')}><RefreshCw size={14} className={phase === 'checking' ? 'animate-spin' : ''} />{t('upd.check')}</Button>

  const pendingCount = tasks.length + (appPending ? 1 : 0)
  const fmtDate = (d: string) => (d ? new Date(d).toLocaleDateString(undefined, { day: '2-digit', month: 'short', year: 'numeric' }) : '')

  return (
    <div className="mx-auto max-w-5xl p-8">
      <div className="mb-6 flex flex-wrap items-end justify-between gap-4">
        <div>
          <p className="text-[13px] text-muted">{u?.lastChecked ? t('uc.checked', { t: new Date(u.lastChecked).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' }) }) : t('uc.sub')}</p>
          <h1 className="mt-0.5 font-display text-[30px] font-semibold tracking-tight">{t('nav.updates')}</h1>
        </div>
        <div className="flex gap-2">
          <Button variant="ghost" disabled={scanning} onClick={() => void scan()}><RefreshCw size={14} className={scanning ? 'animate-spin' : ''} />{t('upd.check')}</Button>
          <Button disabled={pendingCount === 0} onClick={() => void updateAll()}><ArrowUpCircle size={15} />{t('uc.all')}{pendingCount > 0 ? ` (${pendingCount})` : ''}</Button>
        </div>
      </div>

      {/* App */}
      <motion.section initial={{ opacity: 0, y: 10 }} animate={{ opacity: 1, y: 0 }} transition={{ duration: 0.3, ease: EASE }} className="hairline relative mb-5 overflow-hidden rounded-card bg-surface p-6">
        <Aurora still={still} />
        <div className="relative">
          <div className="flex flex-wrap items-center gap-4">
            <Emblem phase={phase} still={still} />
            <div className="min-w-0 flex-1">
              <h2 className="font-display text-[18px] font-semibold">TRM-Craft <span className="font-mono text-[14px] text-muted">v{u?.currentVersion}</span></h2>
              <p className="text-[12.5px] text-muted">
                {phase === 'available' ? t('upd.available', { v: u?.version ?? '' }) : phase === 'downloading' ? t('upd.downloading', { v: u?.version ?? '' }) : phase === 'ready' ? t('upd.ready', { v: u?.version ?? '' })
                  : phase === 'countdown' ? t('upd.countdown', { s: u?.secondsLeft ?? 0 }) : phase === 'installing' ? t('upd.installing') : phase === 'error' ? t('upd.error', { e: u?.error ?? '' }) : phase === 'checking' ? t('upd.checking') : t('upd.uptodate')}
              </p>
            </div>
            {heroAction}
          </div>
          {u?.version && appPending && <VersionFlow from={u.currentVersion} to={u.version} still={still} />}
          {(appPending || phase === 'countdown' || phase === 'installing') && <AppSteps phase={phase} />}
          {phase === 'downloading' && <div className="mt-4 h-1.5 overflow-hidden rounded-full bg-line/10"><motion.div className="h-full rounded-full bg-accent" animate={{ width: `${u?.percent ?? 0}%` }} transition={{ duration: 0.4 }} /></div>}
          <AnimatePresence initial={false}>
            {u?.notes && appPending && (
              <motion.div initial={{ height: 0, opacity: 0 }} animate={{ height: 'auto', opacity: 1 }} exit={{ height: 0, opacity: 0 }} className="mt-5 max-h-64 overflow-y-auto"><Changelog notes={u.notes} /></motion.div>
            )}
          </AnimatePresence>

          <div className="mt-5 border-t border-line/[0.07] pt-4">
            <div className="mb-2 text-[12px] font-semibold uppercase tracking-[0.12em] text-muted">{t('uc.when')}</div>
            <div className="flex flex-wrap items-center gap-3">
              <Segmented id="instmode" value={settings.installMode} onChange={(installMode) => update({ updates: { installMode } })} options={[{ value: 'manual', label: t('uc.when.manual') }, { value: 'idle', label: t('uc.when.idle') }, { value: 'night', label: t('uc.when.night') }]} />
              {settings.installMode === 'night' && (
                <label className="flex items-center gap-2 text-[13px] text-muted"><Moon size={14} /><input type="time" value={settings.nightTime} onChange={(e) => e.target.value && update({ updates: { nightTime: e.target.value } })} className="no-drag hairline h-9 rounded-ctl bg-raised/60 px-3 font-mono text-[13px] text-fg" aria-label={t('uc.when.time')} /></label>
              )}
            </div>
            <p className="mt-2 flex items-center gap-1.5 text-[12px] text-muted"><Coffee size={12} />{settings.installMode === 'idle' ? t('uc.when.idle.hint') : settings.installMode === 'night' ? t('uc.when.night.hint') : t('uc.when.manual.hint')}</p>
          </div>
        </div>
      </motion.section>

      {/* Server, Mods, Java */}
      <section className="hairline mb-5 rounded-card bg-surface p-5">
        <h3 className="mb-1 font-display text-[15px] font-semibold">{t('uc.items')}</h3>
        <p className="mb-2 flex items-center gap-1.5 text-[12px] text-muted"><ShieldCheck size={12} />{t('uc.backupNote')}</p>
        <ul className="divide-y divide-line/[0.07]">
          {servers.length === 0 && <li className="py-6 text-center text-[13px] text-muted">{t('uc.noServers')}</li>}
          {servers.map((s) => {
            const st = sw[s.id]
            const key = `sw:${s.id}`
            const mu = mods[s.id] ?? []
            return (
              <li key={s.id} className="py-1">
                <ul>
                  <ItemRow icon={Server} title={`${s.name} · ${s.loader}`} sub={st?.supported ? `${st.current ?? ''}${st.available ? ` → ${st.latest}` : ''}` : (st?.reason ?? (st ? t('uc.manualSoftware') : '…'))} state={state[key] ?? 'idle'} error={errors[key]}
                    badge={!st ? undefined : st.available ? { text: t('uc.available'), tone: 'new' } : st.supported ? { text: t('uc.current'), tone: 'ok' } : undefined}
                    action={st?.available ? <Button className="h-8" disabled={!stopped(s) || state[key] === 'running'} title={!stopped(s) ? t('uc.stopFirst') : undefined} onClick={() => void runTask(key, () => invoke('servers.updateSoftware', s.id))}>{t('upd.dialog.now')}</Button> : undefined} />
                  {mu.length > 0 && (
                    <li className="ml-12 pb-2">
                      <button onClick={() => setOpen(open === s.id ? null : s.id)} className="no-drag text-[12.5px] text-accent hover:underline">{t('uc.modUpdates', { n: mu.length })}</button>
                      <AnimatePresence initial={false}>{open === s.id && (
                        <motion.ul initial={{ height: 0, opacity: 0 }} animate={{ height: 'auto', opacity: 1 }} exit={{ height: 0, opacity: 0 }} className="mt-2 space-y-1.5 overflow-hidden">
                          {mu.map((m) => { const k = `mod:${s.id}:${m.file}`; return (
                            <li key={m.file} className="flex items-center gap-2 text-[12.5px]"><span className="min-w-0 flex-1 truncate">{m.title} <span className="font-mono text-muted">{m.from} → {m.to}</span></span><StateIcon s={state[k] ?? 'idle'} />{errors[k] && <span className="truncate text-danger">{errors[k]}</span>}<Button className="h-7 px-2.5 text-[12px]" disabled={state[k] === 'running' || state[k] === 'done'} onClick={() => void runTask(k, () => invoke('mods.update', { id: s.id, file: m.file }))}>{t('mods.update')}</Button></li>
                          ) })}
                        </motion.ul>
                      )}</AnimatePresence>
                    </li>
                  )}
                </ul>
              </li>
            )
          })}
        </ul>
        <div className="mt-2 border-t border-line/[0.07] pt-3">
          <div className="mb-1 text-[12px] font-semibold uppercase tracking-[0.12em] text-muted">Java</div>
          <ul>
            {java.length === 0 ? <li className="py-2 text-[12.5px] text-muted">{t('uc.java.none')}</li> : java.map((j) => <ItemRow key={j.major} icon={Wrench} title={`Java ${j.major}`} sub={j.path} state="idle" badge={{ text: t('uc.installed'), tone: 'ok' }} />)}
          </ul>
          <Button variant="ghost" className="mt-2" onClick={async () => { const n = await act(() => invoke('java.repair')); if (n !== undefined) { notify(t('uc.java.repaired', { n })); invoke('java.list').then(setJava).catch(() => {}) } }}><Wrench size={14} />{t('uc.java.repair')}</Button>
        </div>
      </section>

      {/* Einstellungen */}
      <Section title={t('uc.settings')}>
        <Row title={t('upd.channel')} hint={settings.channel === 'beta' ? t('uc.channel.beta') : t('uc.channel.stable')}>
          <Segmented id="chan" value={settings.channel} onChange={(channel) => update({ updates: { channel } })} options={[{ value: 'stable', label: t('upd.channel.stable') }, { value: 'beta', label: t('upd.channel.beta') }]} />
        </Row>
        <Row title={t('upd.auto')} hint={t('upd.auto.hint')}><Switch label={t('upd.auto')} checked={settings.autoInstall} onChange={(autoInstall) => update({ updates: { autoInstall } })} /></Row>
        <Row title={t('uc.modmode')} hint={t('uc.modmode.hint')}>
          <Segmented id="modmode" value={settings.modUpdates} onChange={(modUpdates) => update({ updates: { modUpdates } })} options={[{ value: 'off', label: t('uc.modmode.off') }, { value: 'ask', label: t('uc.modmode.ask') }, { value: 'auto', label: t('uc.modmode.auto') }]} />
        </Row>
        <Row title={t('upd.interval')}>
          <label className="flex items-center gap-2 text-[13px] text-muted"><input type="number" min={1} max={168} value={settings.checkIntervalHours} onChange={(e) => { const v = Number(e.target.value); if (v >= 1 && v <= 168) update({ updates: { checkIntervalHours: Math.floor(v) } }) }} className="no-drag hairline h-9 w-20 rounded-ctl bg-raised/60 px-3 font-mono text-[13px] text-fg tabular-nums" />{t('upd.hours')}</label>
        </Row>
      </Section>

      {/* Zeitleiste */}
      <section className="hairline mt-5 rounded-card bg-surface p-5">
        <h3 className="mb-4 flex items-center gap-2 font-display text-[15px] font-semibold"><History size={15} className="text-accent" />{t('uc.timeline')}</h3>
        {relError ? <p className="text-[13px] text-muted">{t('uc.timeline.error')}</p> : !releases ? <Loader2 className="animate-spin text-muted" size={16} /> : (
          <ol className="relative space-y-4 border-l border-line/[0.12] pl-5">
            {releases.map((r, i) => (
              <motion.li key={r.version} initial={{ opacity: 0, x: -6 }} animate={{ opacity: 1, x: 0 }} transition={{ delay: Math.min(i, 8) * 0.03 }} className="relative">
                <span className={clsx('absolute -left-[26px] top-1.5 h-2.5 w-2.5 rounded-full border-2 border-surface', r.current ? 'bg-accent shadow-[0_0_10px_rgb(var(--accent)/0.7)]' : 'bg-line/30')} />
                <div className="flex flex-wrap items-center gap-2">
                  <span className="font-mono text-[13.5px] font-medium">v{r.version}</span>
                  {r.current && <span className="rounded-full bg-accent/15 px-2 py-0.5 text-[11px] text-accent">{t('uc.running')}</span>}
                  {r.prerelease && <span className="rounded-full bg-warn/15 px-2 py-0.5 text-[11px] text-warn">Beta</span>}
                  <span className="text-[12px] text-muted">{fmtDate(r.date)}</span>
                  {!r.current && <Button variant="ghost" className="ml-auto h-7 px-2.5 text-[12px]" onClick={async () => { if (!window.confirm(t('uc.rollback.confirm', { v: r.version }))) return; await act(() => invoke('updater.rollback', r.version)) }}>{t('uc.rollback')}</Button>}
                </div>
                {r.notes && <p className="mt-1 line-clamp-2 text-[12.5px] text-muted">{r.notes.replace(/^#+\s*/gm, '').replace(/^[-*]\s*/gm, '· ').replace(/\n+/g, ' ')}</p>}
              </motion.li>
            ))}
          </ol>
        )}
      </section>
    </div>
  )
}
