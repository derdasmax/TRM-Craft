import { ChevronDown, Trash2, TriangleAlert } from 'lucide-react'
import clsx from 'clsx'
import { useState } from 'react'
import { extensionKind, LOADER_INFO, type ServerView } from '@trm/core'
import { BackupsTab } from '../components/BackupsTab'
import { ConfigsTab } from '../components/ConfigsTab'
import { Console } from '../components/Console'
import { ErrorBoundary } from '../components/ErrorBoundary'
import { FilesTab } from '../components/FilesTab'
import { ModsTab } from '../components/ModsTab'
import { NetworkGlobal } from '../components/NetworkGlobal'
import { NetworkTab } from '../components/NetworkTab'
import { NoServer } from '../components/NoServer'
import { Overview } from '../components/Overview'
import { PerfTab } from '../components/PerfTab'
import { PlayersTab } from '../components/PlayersTab'
import { SchedulesTab } from '../components/SchedulesTab'
import { ServerActions } from '../components/ServerActions'
import { IconRow, LimitsSection, NotifySection, PropertiesForm, SoftwareSection } from '../components/ServerExtras'
import { ServerIcon } from '../components/ServerIcon'
import { TestPanel, TestServerCard } from '../components/TestServer'
import { StatsPanel } from '../components/StatsPanel'
import { StatusPill } from '../components/StatusPill'
import { Button, Menu, NumberField, Row, Section, Segmented, Switch } from '../components/ui'
import { Uptime } from '../components/Uptime'
import { WorldsTab } from '../components/WorldsTab'
import { act } from '../lib/act'
import { askConfirm, askText } from '../lib/ask'
import { invoke } from '../lib/bridge'
import { supportsMods } from '../lib/ext'
import { useT } from '../lib/i18n'
import { useServerIcon } from '../lib/icons'
import { useStore, type ServerTab } from '../lib/store'
import { num } from '../lib/format'

function SettingsTab({ s }: { s: ServerView }) {
  const t = useT()
  const notify = useStore((x) => x.notify)
  const setPage = useStore((x) => x.setPage)
  const [name, setName] = useState(s.name)
  const [ram, setRam] = useState(s.ramMb)
  const [port, setPort] = useState(s.port)
  const dirty = name !== s.name || ram !== s.ramMb || port !== s.port
  const field = 'field'
  const save = async () => {
    const ok = await act(() => invoke('servers.update', { id: s.id, patch: { name: name.trim() || s.name, ramMb: ram, port } }))
    if (ok) notify(t('srv.saved'))
  }
  return (
    <div className="max-w-[900px]">
      <Section title={t('srv.tab.settings')}>
        <Row title={t('srv.name')}><input value={name} maxLength={40} onChange={(e) => setName(e.target.value)} className={clsx(field, 'w-56')} aria-label={t('srv.name')} /></Row>
        <Row title={t('srv.port')}><NumberField min={1024} max={65535} value={port} onCommit={setPort} className="w-28" label={t('srv.port')} /></Row>
        {s.bedrockPort && <Row title={t('srv.bedrockPort')}><span className="font-mono text-[13px] tabular-nums text-muted">{s.bedrockPort}</span></Row>}
        {s.edition === 'java' && <Row title={t('srv.ram')} hint={t('srv.restartHint')}>
          <label className="flex items-center gap-3 text-[13px] text-muted">
            <input type="range" min={1024} max={Math.max(ram, 16384)} step={512} value={ram} onChange={(e) => setRam(Number(e.target.value))} className="no-drag w-40" aria-label={t('srv.ram')} />
            <span className="w-14 font-mono tabular-nums text-fg">{num(ram / 1024, 1)} GB</span>
          </label>
        </Row>}
        {s.edition === 'java' && <Row title={t('srv.preset')}>
          <Segmented id="preset" value={s.jvmPreset} onChange={(jvmPreset) => act(() => invoke('servers.update', { id: s.id, patch: { jvmPreset } }))} options={[{ value: 'aikar', label: t('srv.preset.aikar') }, { value: 'none', label: t('srv.preset.none') }]} />
        </Row>}
        <Row title={t('srv.autorestart')}><Switch label={t('srv.autorestart')} checked={s.autoRestart} onChange={(autoRestart) => act(() => invoke('servers.update', { id: s.id, patch: { autoRestart } }))} /></Row>
        {s.edition === 'java' && !LOADER_INFO[s.loader].proxy && <Row title={t('srv.smart')} hint={t('srv.smart.hint')}>
          <div className="flex items-center gap-3" data-smart={s.smartStart.enabled ? 'on' : 'off'}>
            {s.smartStart.enabled && <label className="flex items-center gap-1.5 text-[12.5px] text-muted">{t('srv.smart.after')}
              <select className="field" aria-label={t('srv.smart.after')} value={s.smartStart.idleMinutes} onChange={(e) => act(() => invoke('servers.update', { id: s.id, patch: { smartStart: { ...s.smartStart, idleMinutes: Number(e.target.value) } } }))}>
                {[5, 10, 15, 30, 60].map((m) => <option key={m} value={m}>{m} min</option>)}
              </select></label>}
            <Switch label={t('srv.smart')} checked={s.smartStart.enabled} onChange={(enabled) => act(() => invoke('servers.update', { id: s.id, patch: { smartStart: { ...s.smartStart, enabled } } }))} />
          </div>
        </Row>}
        <Row title={t('srv.autostart')}><Switch label={t('srv.autostart')} checked={s.autostart} onChange={(autostart) => act(() => invoke('servers.update', { id: s.id, patch: { autostart } }))} /></Row>
      </Section>
      <SoftwareSection s={s} />
      {!s.testOf && !supportsMods(s) && <div className="mb-6"><TestServerCard server={s} /></div>}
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
        <Button variant="danger" onClick={async () => {
          if (!(await askConfirm(t('srv.delete.confirm', { n: s.name }), { confirm: t('srv.delete'), danger: true }))) return
          if ((await act(async () => { await invoke('servers.delete', s.id); return true })) ) setPage('dashboard')
        }}><Trash2 size={14} strokeWidth={1.75} />{t('srv.delete')}</Button>
        </div>
        <Button onClick={save} disabled={!dirty}>{t('srv.save')}</Button>
      </div>
    </div>
  )
}

const MAIN: ServerTab[] = ['overview', 'console', 'players', 'mods', 'files', 'backups', 'settings']
const MORE: ServerTab[] = ['configs', 'worlds', 'schedules', 'stats', 'perf', 'network']

export function ServerPage() {
  const t = useT()
  const id = useStore((s) => s.selected)
  const s = useStore((x) => (id ? x.servers[id] : undefined))
  const wanted = useStore((x) => x.serverTab)
  const setTab = useStore((x) => x.setServerTab)
  const icon = useServerIcon(s?.id ?? '')
  if (!s) return wanted === 'network' ? <NetworkGlobal /> : <NoServer tab={wanted} />
  const info = LOADER_INFO[s.loader]
  // Nicht jeder Server hat alles: Proxys haben keine Welten, Vanilla keine Mods.
  const can = (x: ServerTab) => (x === 'mods' || x === 'configs' ? supportsMods(s) : x === 'players' || x === 'worlds' ? !info.proxy : true)
  const tab = can(wanted) ? wanted : 'overview'
  const label: Record<ServerTab, string> = {
    overview: t('tab.overview'), console: t('srv.tab.console'), players: t('tab.players'), files: t('tab.files'), worlds: t('tab.worlds'), backups: t('tab.backups'), schedules: t('tab.schedules'),
    perf: t('tab.perf'), network: t('tab.network'), mods: t(extensionKind(s.loader) === 'plugin' ? 'mods.tab.plugin' : 'mods.tab.mod'), settings: t('srv.tab.settings'),
    stats: t('tab.stats'), configs: t(extensionKind(s.loader) === 'plugin' ? 'tab.configs.plugin' : 'tab.configs'),
  }
  const inMore = MORE.includes(tab)
  return (
    <div className="page-pad mx-auto max-w-[1320px]" data-server-page={s.id}>
      <header className="mb-5 flex flex-wrap items-center justify-between gap-x-6 gap-y-3">
        <div className="flex min-w-0 items-center gap-4">
          <ServerIcon name={s.name} size={58} src={icon} />
          <div className="min-w-0">
            <h1 className="t-title truncate pb-1">{s.name}</h1>
            <div className="flex flex-wrap items-center gap-x-2.5 gap-y-1 text-[13px] text-muted">
              <StatusPill status={s.status} sleeping={s.sleeping} />
              <span aria-hidden>·</span><span>{info.label} {s.mcVersion}</span>
              {s.status === 'running' && s.startedAt && <><span aria-hidden>·</span><span>{t('ov.since')} <Uptime since={s.startedAt} /></span></>}
              <span aria-hidden>·</span><span className="font-mono text-[12.5px]">Port {s.port}{s.edition === 'bedrock' ? ' UDP' : ''}{s.bedrockPort ? ` / ${s.bedrockPort} UDP` : ''}</span>
            </div>
          </div>
        </div>
        <ServerActions s={s} />
      </header>
      {s.status === 'crashed' && s.lastCrash && (
        <div className="mb-5 flex gap-3 rounded-tile bg-[rgb(var(--danger-fill)/0.14)] p-4 text-[13px]" role="alert">
          <TriangleAlert size={18} className="mt-0.5 shrink-0 text-danger" strokeWidth={1.9} />
          <div><div className="font-semibold text-danger">{t('srv.crash')}</div><div className="mt-0.5">{s.lastCrash.message}</div>{s.lastCrash.hint && <div className="mt-0.5 text-dim">{s.lastCrash.hint}</div>}</div>
        </div>
      )}
      {s.testOf && <ErrorBoundary variant="inline"><TestPanel key={s.id} server={s} /></ErrorBoundary>}
      <div className="no-bar mb-5 max-w-full overflow-x-auto" data-server-tabs>
        <Segmented id="srvtab" label={t('ov.tabs')} value={tab} onChange={setTab} options={MAIN.filter(can).map((v) => ({ value: v, label: label[v] }))}>
          <Menu label={t('ov.more')} width={190} items={MORE.filter(can).map((v) => ({ label: label[v], active: tab === v, onSelect: () => setTab(v) }))} trigger={(m) => (
            <button type="button" {...m} data-tab-more aria-current={inMore ? 'page' : undefined} className={clsx('relative flex h-[30px] items-center gap-1 whitespace-nowrap rounded-full pl-3.5 pr-2.5 text-[13px]', inMore ? 'font-semibold text-fg' : 'font-medium text-muted hover:text-fg')}>{inMore ? label[tab] : t('ov.more')}<ChevronDown size={14} strokeWidth={2} /></button>
          )} />
        </Segmented>
      </div>
      <div key={tab} className="page-in"><ErrorBoundary variant="page" resetKey={`${s.id}:${tab}`}>{tab === 'overview' ? <Overview key={s.id} server={s} />
          : tab === 'console' ? <Console key={s.id} server={s} full />
          : tab === 'players' ? <PlayersTab key={s.id} server={s} />
          : tab === 'files' ? <FilesTab key={s.id} server={s} />
          : tab === 'worlds' ? <WorldsTab key={s.id} server={s} />
          : tab === 'backups' ? <BackupsTab key={s.id} server={s} />
          : tab === 'schedules' ? <SchedulesTab key={s.id} server={s} />
          : tab === 'perf' ? <PerfTab key={s.id} server={s} />
          : tab === 'network' ? <NetworkTab key={s.id} server={s} />
          : tab === 'configs' ? <ConfigsTab key={s.id} server={s} />
          : tab === 'stats' ? <StatsPanel key={s.id} serverId={s.id} />
          : tab === 'mods' ? <ModsTab key={s.id} server={s} /> : <SettingsTab key={s.id} s={s} />}</ErrorBoundary></div>
    </div>
  )
}
