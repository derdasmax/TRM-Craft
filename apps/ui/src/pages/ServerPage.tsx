import { ArrowLeft, Trash2, TriangleAlert } from 'lucide-react'
import { askText } from '../lib/ask'
import { useState } from 'react'
import clsx from 'clsx'
import { extensionKind, type ServerView } from '@trm/core'
import { Console } from '../components/Console'
import { ErrorBoundary } from '../components/ErrorBoundary'
import { IconRow, LimitsSection, NotifySection, PropertiesForm, SoftwareSection } from '../components/ServerExtras'
import { LOADER_INFO } from '@trm/core'
import { supportsMods } from '../lib/ext'
import { BackupsTab } from '../components/BackupsTab'
import { FilesTab } from '../components/FilesTab'
import { NetworkTab } from '../components/NetworkTab'
import { NetworkGlobal } from '../components/NetworkGlobal'
import { PerfTab } from '../components/PerfTab'
import { PlayersTab } from '../components/PlayersTab'
import { SchedulesTab } from '../components/SchedulesTab'
import { WorldsTab } from '../components/WorldsTab'
import { ModsTab } from '../components/ModsTab'
import { NoServer } from '../components/NoServer'
import { ServerActions } from '../components/ServerActions'
import { StatusPill } from '../components/StatusPill'
import { HealthBadge } from '../components/HealthBadge'
import { Button, Row, Section, Segmented, Switch } from '../components/ui'
import { act } from '../lib/act'
import { invoke } from '../lib/bridge'
import { useT } from '../lib/i18n'
import { useStore } from '../lib/store'

function SettingsTab({ s }: { s: ServerView }) {
  const t = useT()
  const notify = useStore((x) => x.notify)
  const setPage = useStore((x) => x.setPage)
  const [name, setName] = useState(s.name)
  const [ram, setRam] = useState(s.ramMb)
  const [port, setPort] = useState(s.port)
  const dirty = name !== s.name || ram !== s.ramMb || port !== s.port
  const field = 'no-drag hairline h-9 select-text rounded-ctl bg-raised/60 px-3 text-[13px] outline-none focus:border-accent/50'
  const save = async () => {
    const ok = await act(() => invoke('servers.update', { id: s.id, patch: { name: name.trim() || s.name, ramMb: ram, port } }))
    if (ok) notify(t('srv.saved'))
  }
  return (
    <div className="max-w-2xl">
      <Section title={t('srv.tab.settings')}>
        <Row title={t('srv.name')}><input value={name} maxLength={40} onChange={(e) => setName(e.target.value)} className={clsx(field, 'w-56')} aria-label={t('srv.name')} /></Row>
        <Row title={t('srv.port')}><input type="number" min={1024} max={65535} value={port} onChange={(e) => setPort(Number(e.target.value))} className={clsx(field, 'w-28 font-mono tabular-nums')} aria-label={t('srv.port')} /></Row>
        {s.bedrockPort && <Row title={t('srv.bedrockPort')}><span className="font-mono text-[13px] tabular-nums text-muted">{s.bedrockPort}</span></Row>}
        {s.edition === 'java' && <Row title={t('srv.ram')} hint={t('srv.restartHint')}>
          <label className="flex items-center gap-3 text-[13px] text-muted">
            <input type="range" min={1024} max={Math.max(ram, 16384)} step={512} value={ram} onChange={(e) => setRam(Number(e.target.value))} className="no-drag w-40 accent-[rgb(var(--accent))]" aria-label={t('srv.ram')} />
            <span className="w-14 font-mono tabular-nums text-fg">{(ram / 1024).toFixed(1)} GB</span>
          </label>
        </Row>}
        {s.edition === 'java' && <Row title={t('srv.preset')}>
          <Segmented id="preset" value={s.jvmPreset} onChange={(jvmPreset) => act(() => invoke('servers.update', { id: s.id, patch: { jvmPreset } }))} options={[{ value: 'aikar', label: t('srv.preset.aikar') }, { value: 'none', label: t('srv.preset.none') }]} />
        </Row>}
        <Row title={t('srv.autorestart')}><Switch label={t('srv.autorestart')} checked={s.autoRestart} onChange={(autoRestart) => act(() => invoke('servers.update', { id: s.id, patch: { autoRestart } }))} /></Row>
        {s.edition === 'java' && !LOADER_INFO[s.loader].proxy && <Row title={t('srv.smart')} hint={t('srv.smart.hint')}>
          <div className="flex items-center gap-3" data-smart={s.smartStart.enabled ? 'on' : 'off'}>
            {s.smartStart.enabled && <label className="flex items-center gap-1.5 text-[12.5px] text-muted">{t('srv.smart.after')}
              <select className="no-drag rounded-ctl bg-surface px-2 py-1 text-fg" aria-label={t('srv.smart.after')} value={s.smartStart.idleMinutes} onChange={(e) => act(() => invoke('servers.update', { id: s.id, patch: { smartStart: { ...s.smartStart, idleMinutes: Number(e.target.value) } } }))}>
                {[5, 10, 15, 30, 60].map((m) => <option key={m} value={m}>{m} min</option>)}
              </select></label>}
            <Switch label={t('srv.smart')} checked={s.smartStart.enabled} onChange={(enabled) => act(() => invoke('servers.update', { id: s.id, patch: { smartStart: { ...s.smartStart, enabled } } }))} />
          </div>
        </Row>}
        <Row title={t('srv.autostart')}><Switch label={t('srv.autostart')} checked={s.autostart} onChange={(autostart) => act(() => invoke('servers.update', { id: s.id, patch: { autostart } }))} /></Row>
      </Section>
      <SoftwareSection s={s} />
      <LimitsSection s={s} />
      {LOADER_INFO[s.loader].edition === 'java' && !LOADER_INFO[s.loader].proxy && <Section title={t('ss.icon')}><IconRow s={s} /></Section>}
      {!LOADER_INFO[s.loader].proxy && <PropertiesForm s={s} />}
      <NotifySection s={s} />
      <div className="flex items-center justify-between gap-3">
        <div className="flex gap-2">
        <Button variant="ghost" disabled={s.status !== 'stopped' && s.status !== 'crashed'} onClick={async () => {
          const n = await askText(t('cl.name'), `${s.name} (Kopie)`, { confirm: 'Klonen' })
          if (!n) return
          const c = await act(() => invoke('servers.clone', { id: s.id, name: n }))
          if (c) { notify(t('cl.done')); useStore.getState().openServer(c.id) }
        }}>{t('cl.clone')}</Button>
        <Button variant="ghost" onClick={async () => {
          if (!window.confirm(t('srv.delete.confirm', { n: s.name }))) return
          if ((await act(async () => { await invoke('servers.delete', s.id); return true })) ) setPage('dashboard')
        }} className="text-danger"><Trash2 size={14} strokeWidth={1.75} />{t('srv.delete')}</Button>
        </div>
        <Button onClick={save} disabled={!dirty}>{t('srv.save')}</Button>
      </div>
    </div>
  )
}

export function ServerPage() {
  const t = useT()
  const id = useStore((s) => s.selected)
  const s = useStore((x) => (id ? x.servers[id] : undefined))
  const setPage = useStore((x) => x.setPage)
  const all = Object.values(useStore((x) => x.servers)).sort((a, b) => a.createdAt.localeCompare(b.createdAt))
  const tab = useStore((x) => x.serverTab)
  const setTab = useStore((x) => x.setServerTab)
  // Ohne Server: schöner leerer Zustand statt stillem Rückfall auf das Dashboard.
  if (!s) return tab === 'network' ? <NetworkGlobal /> : <NoServer tab={tab} />
  return (
    <div className="flex h-full flex-col p-8">
      <div className="mb-4 flex items-center gap-3">
        <button onClick={() => setPage('dashboard')} className="no-drag inline-flex w-fit items-center gap-1.5 text-[13px] text-muted transition-colors hover:text-fg"><ArrowLeft size={14} strokeWidth={1.75} />{t('srv.back')}</button>
        {all.length > 1 && (
          <label className="hairline ml-auto flex items-center gap-2 rounded-ctl bg-surface px-3 text-[12.5px] text-muted">
            {t('srv.pick')}
            <select value={s.id} onChange={(e) => useStore.setState({ selected: e.target.value })} className="no-drag h-9 max-w-[220px] cursor-pointer bg-transparent text-[13px] text-fg outline-none" aria-label={t('srv.pick')}>
              {all.map((x) => <option key={x.id} value={x.id} className="bg-surface">{x.name}</option>)}
            </select>
          </label>
        )}
      </div>
      <div className="mb-5 flex flex-wrap items-center justify-between gap-4">
        <div>
          <h1 className="font-display text-[24px] font-semibold tracking-tight">{s.name}</h1>
          <div className="mt-1 flex flex-wrap items-center gap-3"><StatusPill status={s.status} /><HealthBadge id={s.id} /><span className="font-mono text-[12px] text-muted">{s.loader} {s.mcVersion} · :{s.port}{s.edition === 'bedrock' ? ' UDP' : ''}{s.bedrockPort ? ` · :${s.bedrockPort} UDP` : ''}</span>{s.players.length > 0 && <span className="text-[12.5px] text-muted">{s.players.join(', ')}</span>}</div>
        </div>
        <ServerActions s={s} />
      </div>
      {s.status === 'crashed' && s.lastCrash && (
        <div className="page-in mb-4 flex gap-3 rounded-card bg-danger/10 p-4 text-[13px]" role="alert">
          <TriangleAlert size={18} className="mt-0.5 shrink-0 text-danger" strokeWidth={1.75} />
          <div><div className="font-semibold text-danger">{t('srv.crash')}</div><div className="mt-0.5">{s.lastCrash.message}</div>{s.lastCrash.hint && <div className="mt-0.5 text-muted">{s.lastCrash.hint}</div>}</div>
        </div>
      )}
      <div className="mb-4 max-w-full overflow-x-auto pb-1">
        <Segmented id="srvtab" value={tab} onChange={setTab} options={[
          { value: 'console' as const, label: t('srv.tab.console') },
          ...(!LOADER_INFO[s.loader].proxy ? [{ value: 'players' as const, label: t('tab.players') }] : []),
          { value: 'files' as const, label: t('tab.files') },
          ...(!LOADER_INFO[s.loader].proxy ? [{ value: 'worlds' as const, label: t('tab.worlds') }] : []),
          { value: 'backups' as const, label: t('tab.backups') },
          { value: 'schedules' as const, label: t('tab.schedules') },
          { value: 'perf' as const, label: t('tab.perf') },
          { value: 'network' as const, label: t('tab.network') },
          ...(supportsMods(s) ? [{ value: 'mods' as const, label: t(extensionKind(s.loader) === 'plugin' ? 'mods.tab.plugin' : 'mods.tab.mod') }] : []),
          { value: 'settings' as const, label: t('srv.tab.settings') },
        ]} />
      </div>
      <div className="min-h-0 flex-1 overflow-y-auto"><ErrorBoundary variant="page" resetKey={`${s.id}:${tab}`}>{tab === 'console' ? <Console server={s} />
          : tab === 'players' ? <PlayersTab key={s.id} server={s} />
          : tab === 'files' ? <FilesTab key={s.id} server={s} />
          : tab === 'worlds' ? <WorldsTab key={s.id} server={s} />
          : tab === 'backups' ? <BackupsTab key={s.id} server={s} />
          : tab === 'schedules' ? <SchedulesTab key={s.id} server={s} />
          : tab === 'perf' ? <PerfTab key={s.id} server={s} />
          : tab === 'network' ? <NetworkTab key={s.id} server={s} />
          : tab === 'mods' ? <ModsTab key={s.id} server={s} /> : <SettingsTab key={s.id} s={s} />}</ErrorBoundary></div>
    </div>
  )
}
