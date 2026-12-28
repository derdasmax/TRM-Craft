import clsx from 'clsx'
import { Check, ChevronDown, Download, Loader2, RefreshCw, Server, Wrench, XCircle } from 'lucide-react'
import { useCallback, useEffect, useMemo, useState, type ReactNode } from 'react'
import type { ModUpdate, ReleaseInfo, ServerView, SoftwareStatus } from '@trm/core'
import { Changelog } from '../components/Changelog'
import { Logo } from '../components/Logo'
import { ServerIcon } from '../components/ServerIcon'
import { Button, NumberField, PageHead, Row, Section, Segmented, Switch } from '../components/ui'
import { Bar } from '../components/UpdateDialog'
import { act } from '../lib/act'
import { askConfirm } from '../lib/ask'
import { invoke } from '../lib/bridge'
import { loaderLabel, supportsMods } from '../lib/ext'
import { useT, type Key } from '../lib/i18n'
import { byAge } from '../lib/servers'
import { useStore } from '../lib/store'
import { appVersion, clock, locale } from '../lib/format'

type ItemState = 'idle' | 'running' | 'done' | 'error'
const STEPS: Key[] = ['uc.step.download', 'uc.step.verify', 'uc.step.stop', 'uc.step.install', 'uc.step.restart']

/** Schritte eines App-Updates. Der aktive Schritt folgt der Phase des Updaters. */
function AppSteps({ phase }: { phase: string }) {
  const t = useT()
  const at = phase === 'downloading' ? 0 : phase === 'ready' || phase === 'countdown' ? 2 : phase === 'installing' ? 3 : -1
  return (
    <ol className="mt-5 flex flex-wrap gap-x-5 gap-y-2 text-[12.5px]" aria-label={t('uc.steps')}>
      {STEPS.map((k, i) => (
        <li key={k} aria-current={i === at ? 'step' : undefined} className={clsx('flex items-center gap-1.5', i <= at ? 'text-fg' : 'text-muted')}>
          {i < at ? <Check size={13} className="text-accent" strokeWidth={3} /> : <span className={clsx('h-[7px] w-[7px] rounded-full', i === at ? 'bg-accent' : 'bg-line/25')} />}{t(k)}
        </li>
      ))}
    </ol>
  )
}

function StateIcon({ s }: { s: ItemState }) {
  if (s === 'running') return <Loader2 size={15} className="animate-spin text-accent" />
  if (s === 'done') return <Check size={15} className="text-accent" strokeWidth={3} />
  if (s === 'error') return <XCircle size={15} className="text-danger" />
  return null
}

function Item({ lead, title, sub, status, state, error, action }: { lead: ReactNode; title: string; sub?: string; status?: ReactNode; state: ItemState; error?: string; action?: ReactNode }) {
  return (
    <div className="flex items-center gap-3.5 py-3">
      {lead}
      <div className="min-w-0 flex-1"><div className="truncate text-[14px] font-semibold">{title}</div>{(error || sub) && <div className={clsx('truncate text-[12.5px]', error ? 'text-danger' : 'text-muted')} title={error ?? sub}>{error ?? sub}</div>}</div>
      <StateIcon s={state} />{status}{action}
    </div>
  )
}

export function UpdatesPage() {
  const t = useT()
  const u = useStore((s) => s.updater)
  const settings = useStore((s) => s.settings.updates)
  const update = useStore((s) => s.update)
  const notify = useStore((s) => s.notify)
  const map = useStore((s) => s.servers)
  const servers = useMemo(() => byAge(map), [map])
  const [releases, setReleases] = useState<ReleaseInfo[] | null>(null)
  const [relError, setRelError] = useState(false)
  const [sw, setSw] = useState<Record<string, SoftwareStatus>>({})
  const [mods, setMods] = useState<Record<string, ModUpdate[]>>({})
  const [java, setJava] = useState<{ major: number; path: string }[]>([])
  const [state, setState] = useState<Record<string, ItemState>>({})
  const [errors, setErrors] = useState<Record<string, string>>({})
  const [scanning, setScanning] = useState(false)
  const [running, setRunning] = useState(false)
  const [open, setOpen] = useState<string | null>(null)

  const mark = (k: string, v: ItemState, e?: string) => {
    setState((p) => ({ ...p, [k]: v }))
    setErrors((p) => { const n = { ...p }; delete n[k]; if (e) n[k] = e; return n })
  }
  const ids = servers.map((s) => s.id).join(',')
  const scan = useCallback(async () => {
    setScanning(true)
    const list = Object.values(useStore.getState().servers)
    void invoke('updater.check').catch(() => {})
    await Promise.all([
      invoke('updater.releases').then((r) => { setReleases(r); setRelError(false) }).catch(() => setRelError(true)),
      invoke('java.list').then(setJava).catch(() => {}),
      ...list.map((s) => invoke('servers.softwareStatus', s.id).then((r) => setSw((p) => ({ ...p, [s.id]: r }))).catch(() => {})),
      ...list.filter(supportsMods).map((s) => invoke('mods.checkUpdates', s.id).then((r) => setMods((p) => ({ ...p, [s.id]: r }))).catch(() => {})),
    ])
    setScanning(false)
  }, [])
  useEffect(() => { void scan() }, [scan, ids])

  const stopped = (s: ServerView) => s.status === 'stopped' || s.status === 'crashed'
  const phase = u?.phase ?? 'idle'
  const appPending = phase === 'available' || phase === 'ready' || phase === 'downloading'
  // „Alle aktualisieren“ fasst nur an, was gerade geht: Die Software laufender Server bleibt außen vor.
  const tasks = useMemo(() => {
    const list: { key: string; run: () => Promise<unknown> }[] = []
    for (const s of servers) {
      if (sw[s.id]?.available && stopped(s)) list.push({ key: `sw:${s.id}`, run: () => invoke('servers.updateSoftware', s.id) })
      for (const m of mods[s.id] ?? []) list.push({ key: `mod:${s.id}:${m.file}`, run: () => invoke('mods.update', { id: s.id, file: m.file }) })
    }
    return list
  }, [servers, sw, mods])
  const runTask = async (key: string, fn: () => Promise<unknown>) => {
    mark(key, 'running')
    try { await fn(); mark(key, 'done') } catch (e) { mark(key, 'error', e instanceof Error ? e.message : String(e)) }
  }
  const updateAll = async () => {
    setRunning(true)
    for (const task of tasks) await runTask(task.key, task.run)
    if (phase === 'available') await invoke('updater.download').catch(() => {})
    setRunning(false)
    void scan()
  }
  const pending = tasks.length + (phase === 'available' ? 1 : 0)
  const v = { v: appVersion(u?.version) }
  const line = phase === 'available' ? t('upd.available', v) : phase === 'downloading' ? t('upd.downloading', v) : phase === 'ready' ? t('upd.ready', v)
    : phase === 'countdown' ? t('upd.countdown', { s: u?.secondsLeft ?? 0 }) : phase === 'installing' ? t('upd.installing') : phase === 'error' ? t('upd.error', { e: u?.error ?? '' }) : phase === 'checking' ? t('upd.checking') : t('upd.uptodate')
  const mode = settings.installMode
  const now = releases?.find((r) => r.current)

  return (
    <div className="page-pad mx-auto max-w-[1080px]">
      <PageHead title={t('nav.updates')} sub={u?.lastChecked ? t('uc.checked', { t: clock(u.lastChecked) }) : t('uc.sub')}>
        <Button variant="ghost" disabled={scanning} onClick={() => void scan()}><RefreshCw size={14} strokeWidth={2} className={scanning ? 'animate-spin' : ''} />{t('upd.check')}</Button>
        {pending > 0 && <Button disabled={running} onClick={() => void updateAll()}>{t('uc.all')} ({pending})</Button>}
      </PageHead>

      <section className="card mb-6 p-6" data-app-update={phase}>
        <div className="flex flex-wrap items-center gap-4">
          <Logo size={54} id="upage" />
          <div className="min-w-0 flex-1">
            <h2 className="t-head">TRM-Craft <span className="font-mono text-[14px] font-medium text-muted">{appVersion(u?.currentVersion)}{appPending && u?.version ? <> → <span className="text-accent">{appVersion(u.version)}</span></> : null}</span></h2>
            <p className={clsx('mt-0.5 text-[13px]', phase === 'error' ? 'text-danger' : 'text-muted')}>{line}</p>
          </div>
          {phase === 'available' && <Button onClick={() => void act(() => invoke('updater.download'))}><Download size={15} strokeWidth={2} />{t('upd.dialog.now')}</Button>}
          {phase === 'ready' && <Button onClick={() => void act(() => invoke('updater.installNow'))}><RefreshCw size={15} strokeWidth={2} />{t('upd.dialog.restart')}</Button>}
          {phase === 'downloading' && <span className="text-[21px] font-bold tabular-nums">{Math.round(u?.percent ?? 0)} %</span>}
        </div>
        {(appPending || phase === 'countdown' || phase === 'installing') && <AppSteps phase={phase} />}
        {phase === 'downloading' && <div className="mt-4"><Bar value={u?.percent ?? 0} label={t('upd.title.downloading')} /></div>}
        {u?.notes && appPending && <div className="mt-5 max-h-64 overflow-y-auto"><Changelog notes={u.notes} /></div>}
        <div className="mt-5 flex flex-wrap items-center gap-x-4 gap-y-2.5 border-t border-line/[0.07] pt-5">
          <span className="text-[13.5px] font-medium">{t('uc.when')}</span>
          <Segmented id="instmode" label={t('uc.when')} value={mode} onChange={(installMode) => void update({ updates: { installMode } })} options={[{ value: 'manual', label: t('uc.when.manual') }, { value: 'idle', label: t('uc.when.idle') }, { value: 'night', label: t('uc.when.night') }]} />
          {mode === 'night' && <input type="time" value={settings.nightTime} onChange={(e) => e.target.value && void update({ updates: { nightTime: e.target.value } })} className="field font-mono" aria-label={t('uc.when.time')} />}
          <p className="w-full text-[12.5px] text-muted">{t(mode === 'idle' ? 'uc.when.idle.hint' : mode === 'night' ? 'uc.when.night.hint' : 'uc.when.manual.hint')}</p>
        </div>
      </section>

      {now?.notes && !appPending && (
        <section className="mb-6" data-news={now.version}>
          <h2 className="mb-2 px-1 text-[13px] font-semibold text-dim">{t('uc.news', { v: appVersion(now.version) })}</h2>
          <div className="card max-h-[340px] overflow-y-auto px-6 py-5"><Changelog notes={now.notes} /></div>
        </section>
      )}

      <section className="mb-6">
        <h2 className="mb-2 px-1 text-[13px] font-semibold text-dim">{t('uc.items')}</h2>
        <div className="card divide-y divide-line/[0.06] px-5 py-1">
          {servers.length === 0 && <p className="py-7 text-center text-[13px] text-muted">{t('uc.noServers')}</p>}
          {servers.map((s) => {
            const st = sw[s.id], key = `sw:${s.id}`, mu = mods[s.id] ?? []
            return (
              <div key={s.id}>
                <Item lead={<ServerIcon name={s.name} size={38} />} title={s.name} state={state[key] ?? 'idle'} error={errors[key]}
                  sub={!st ? `${loaderLabel(s)} ${s.mcVersion}` : st.supported ? `${loaderLabel(s)} ${s.mcVersion}${s.build ? `-${s.build}` : ''}${st.available ? ` → ${st.latest}` : ''}${st.available && !stopped(s) ? ` · ${t('uc.stopFirst')}` : ''}` : (st.reason ?? t('uc.manualSoftware'))}
                  status={!st ? undefined : st.supported && !st.available ? <span className="text-[12.5px] text-muted">{t('uc.current')}</span> : undefined}
                  action={st?.available ? <Button size="sm" className="!h-8 !px-3.5" disabled={!stopped(s) || state[key] === 'running'} title={!stopped(s) ? t('uc.stopFirst') : undefined} onClick={() => void runTask(key, () => invoke('servers.updateSoftware', s.id))}>{t('upd.dialog.now')}</Button> : undefined} />
                {mu.length > 0 && (
                  <div className="pb-3 pl-[52px]">
                    <button aria-expanded={open === s.id} onClick={() => setOpen(open === s.id ? null : s.id)} className="no-drag flex items-center gap-1 text-[13px] font-medium text-accent">{t('uc.modUpdates', { n: mu.length })}<ChevronDown size={14} className={clsx('transition-transform duration-300 ease-spring', open === s.id && 'rotate-180')} /></button>
                    {open === s.id && <ul className="page-in mt-2 space-y-1.5">{mu.map((m) => { const k = `mod:${s.id}:${m.file}`; return (
                      <li key={m.file} className="flex items-center gap-2.5 text-[13px]"><span className="min-w-0 flex-1 truncate">{m.title} <span className={clsx('text-[12.5px]', errors[k] ? 'text-danger' : 'text-muted')}>{errors[k] ?? `${m.from} → ${m.to}`}</span></span><StateIcon s={state[k] ?? 'idle'} /><Button variant="ghost" size="sm" disabled={state[k] === 'running' || state[k] === 'done'} onClick={() => void runTask(k, () => invoke('mods.update', { id: s.id, file: m.file }))}>{t('mods.update')}</Button></li>
                    ) })}</ul>}
                  </div>
                )}
              </div>
            )
          })}
          <Item lead={<span className="grid h-[38px] w-[38px] shrink-0 place-items-center rounded-[11px] bg-line/[0.08] text-dim"><Server size={17} strokeWidth={1.8} /></span>} title="Java" sub={java.length ? java.map((j) => `Java ${j.major}`).join(', ') : t('uc.java.none')} state="idle"
            action={<Button variant="ghost" size="sm" className="!h-8 !px-3.5" onClick={async () => { if (!(await askConfirm(t('uc.java.ask'), { confirm: t('uc.java.repair') }))) return; const n = await act(() => invoke('java.repair')); if (n !== undefined) { notify(t('uc.java.repaired', { n })); invoke('java.list').then(setJava).catch(() => {}) } }}><Wrench size={13} strokeWidth={2} />{t('uc.java.repair')}</Button>} />
        </div>
        <p className="mt-2 px-1 text-[12.5px] text-muted">{t('uc.backupNote')}</p>
      </section>

      <Section title={t('uc.settings')}>
        <Row title={t('upd.channel')} hint={t(settings.channel === 'beta' ? 'uc.channel.beta' : 'uc.channel.stable')}><Segmented id="chan" label={t('upd.channel')} value={settings.channel} onChange={(channel) => void update({ updates: { channel } })} options={[{ value: 'stable', label: t('upd.channel.stable') }, { value: 'beta', label: t('upd.channel.beta') }]} /></Row>
        <Row title={t('upd.auto')} hint={t('upd.auto.hint')}><Switch label={t('upd.auto')} checked={settings.autoInstall} onChange={(autoInstall) => void update({ updates: { autoInstall } })} /></Row>
        <Row title={t('uc.modmode')} hint={t('uc.modmode.hint')}><Segmented id="modmode" label={t('uc.modmode')} value={settings.modUpdates} onChange={(modUpdates) => void update({ updates: { modUpdates } })} options={[{ value: 'off', label: t('uc.modmode.off') }, { value: 'ask', label: t('uc.modmode.ask') }, { value: 'auto', label: t('uc.modmode.auto') }]} /></Row>
        <Row title={t('upd.interval')}><div className="flex items-center gap-2 text-[13px] text-muted"><NumberField min={1} max={168} value={settings.checkIntervalHours} onCommit={(checkIntervalHours) => void update({ updates: { checkIntervalHours } })} label={t('upd.interval')} className="w-20" />{t('upd.hours')}</div></Row>
      </Section>

      <section>
        <h2 className="mb-2 px-1 text-[13px] font-semibold text-dim">{t('uc.timeline')}</h2>
        <div className="card divide-y divide-line/[0.06] px-5 py-1">
          {relError && !releases ? <p className="py-5 text-[13px] text-muted">{t('uc.timeline.error')}</p> : !releases ? <div className="skeleton my-4 h-12 rounded-[12px]" /> : releases.map((r) => (
            <div key={r.version} className="py-3.5" data-release={r.version}>
              <div className="flex min-h-[28px] flex-wrap items-center gap-2.5">
                <span className="font-mono text-[14px] font-medium">{appVersion(r.version)}</span>
                {r.current && <span className="rounded-full bg-accent/15 px-2.5 py-0.5 text-[12px] font-medium text-accent">{t('uc.running')}</span>}
                {r.prerelease && <span className="rounded-full bg-warn/15 px-2.5 py-0.5 text-[12px] font-medium text-warn">Beta</span>}
                <span className="text-[12.5px] text-muted">{r.date ? new Date(r.date).toLocaleDateString(locale(), { day: '2-digit', month: 'short', year: 'numeric' }) : ''}</span>
                {!r.current && r.installable !== false && <Button variant="ghost" size="sm" className="ml-auto" onClick={async () => { if (await askConfirm(t('uc.rollback.confirm', { v: appVersion(r.version) }), { confirm: t('uc.rollback'), danger: true })) await act(() => invoke('updater.rollback', r.version)) }}>{t('uc.rollback')}</Button>}
              </div>
              {r.notes && <p className="mt-1 line-clamp-2 text-[13px] text-muted">{r.notes.replace(/^#+\s*/gm, '').replace(/^[-*]\s*/gm, '').replace(/\n+/g, ' · ')}</p>}
            </div>
          ))}
        </div>
      </section>
    </div>
  )
}
