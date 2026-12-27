import type { AutostartMode, MigrationReport, SetupPartition, SetupState } from '@trm/core'
import { FolderSync, HardDrive, Info, TriangleAlert } from 'lucide-react'
import { useCallback, useEffect, useState, type ReactNode } from 'react'
import { act } from '../lib/act'
import { invoke } from '../lib/bridge'
import { useStore } from '../lib/store'
import { useT } from '../lib/i18n'
import { Button, Segmented, Switch } from './ui'

const gb = (b: number) => `${(b / 1024 ** 3).toFixed(b < 10 * 1024 ** 3 ? 1 : 0)} GB`
export const osLabel = (os: string) => (os === 'windows' ? 'Windows' : 'Linux')

export function useSetup() {
  const [state, setState] = useState<SetupState | null>(null)
  const load = useCallback(() => invoke('setup.state').then(setState).catch(() => {}), [])
  useEffect(() => { void load() }, [load])
  return { state, load }
}

/** Startet nach einer Umstellung neu. Vorher sagt ein Fenster, was passiert ist. */
function done(r: MigrationReport, what: string) {
  const n = r.servers_imported.length
  const lines = [what, n > 0 ? `${n} Server kopiert (${gb(r.bytes_copied)}): ${r.servers_imported.join(', ')}.` : '', ...r.warnings, 'TRM-Craft startet jetzt neu.']
  window.alert(lines.filter(Boolean).join('\n'))
  void invoke('app.relaunch')
}

function Progress() {
  const p = useStore((s) => s.progress['setup'])
  return (
    <div role="status" className="space-y-1.5">
      <div className="text-[12.5px] text-muted">{p ? `${p.label} ${p.percent ?? 0} %` : 'Wird vorbereitet …'}</div>
      <div className="h-1.5 overflow-hidden rounded-full bg-raised"><div className="h-full rounded-full bg-accent transition-[width] duration-300" style={{ width: `${p?.percent ?? 0}%` }} /></div>
    </div>
  )
}

const Note = ({ icon, warn, children }: { icon: ReactNode; warn?: boolean; children: ReactNode }) => (
  <div className={`flex items-start gap-3 rounded-card p-3 text-[13px] leading-relaxed ${warn ? 'bg-warn/10' : 'bg-raised/60'}`}>{icon}<div className="min-w-0 flex-1">{children}</div></div>
)

export function AutostartControl() {
  const { state, load } = useSetup()
  if (!state) return <span className="text-[12.5px] text-muted">Wird geladen …</span>
  const options: { value: AutostartMode; label: string }[] = [{ value: 'off', label: 'Aus' }, { value: 'login', label: 'Bei der Anmeldung' }]
  if (state.os === 'linux') options.push({ value: 'service', label: 'Als Dienst' })
  return <Segmented id="autostart" value={state.autostart} options={options} onChange={async (mode) => { await act(() => invoke('setup.autostart', { mode })); void load() }} />
}

export function DualBootPanel() {
  const { state, load } = useSetup()
  const [parts, setParts] = useState<SetupPartition[] | null>(null)
  const [pick, setPick] = useState<string | null>(null)
  const [copy, setCopy] = useState(true)
  const [busy, setBusy] = useState(false)
  const own = state && !state.shared
  useEffect(() => { if (own) invoke('setup.partitions').then(setParts).catch(() => setParts([])) }, [own])
  if (!state) return <div className="text-[12.5px] text-muted">Wird geladen …</div>
  const run = async (fn: () => Promise<void>) => { setBusy(true); await act(fn); setBusy(false); void load() }
  const other = state.os === 'windows' ? 'linux' : 'windows'

  if (state.shared) {
    const sh = state.shared; const seen = sh.visits[other]
    return (
      <div className="space-y-3" data-dual={sh.active ? 'active' : 'missing'}>
        <Note icon={sh.active ? <FolderSync size={16} className="mt-0.5 shrink-0 text-accent" /> : <TriangleAlert size={16} className="mt-0.5 shrink-0 text-warn" />} warn={!sh.active}>
          {sh.active ? <>Windows und Linux benutzen denselben Ordner: <span className="select-text font-mono text-[12px]">{sh.path}</span>. Server, Welten, Backups und App-Einstellungen gelten für beide. Passwörter und Schlüssel bleiben auf jedem System für sich.</>
            : <>Der gemeinsame Ordner <span className="select-text font-mono text-[12px]">{sh.path}</span> {sh.mounted ? 'ist wieder da. Starte TRM-Craft neu, um ihn zu benutzen.' : 'ist gerade nicht erreichbar. TRM-Craft arbeitet solange mit einem eigenen Ordner auf diesem System.'}</>}
        </Note>
        <div className="text-[12.5px] text-muted">{seen ? `Zuletzt unter ${osLabel(other)} benutzt: ${new Date(seen.lastMs).toLocaleString('de-DE')} (Version ${seen.version}).` : `Unter ${osLabel(other)} noch nicht eingerichtet: Starte TRM-Craft dort und wähle dieselbe Partition.`}</div>
        {busy ? <Progress /> : (
          <div className="flex flex-wrap gap-2">
            {!sh.active && <Button onClick={() => void invoke('app.relaunch')}>Neu starten</Button>}
            <Button variant="ghost" onClick={() => {
              const text = sh.active ? 'Wieder einen eigenen Ordner benutzen? Alle Server werden auf dieses System kopiert. Der gemeinsame Ordner bleibt bestehen, wird hier aber nicht mehr aktualisiert.' : 'Den gemeinsamen Ordner auf diesem System vergessen? Die Dateien darin bleiben erhalten.'
              if (window.confirm(text)) void run(async () => done(await invoke('setup.unshare', { copy: sh.active }), 'Dieses System benutzt jetzt wieder eigene Daten.'))
            }}>Gemeinsamen Ordner nicht mehr benutzen</Button>
          </div>
        )}
      </div>
    )
  }

  const chosen = parts?.find((p) => p.uuid === pick)
  const share = async (path: string) => done(await invoke('setup.share', { path, copy }), 'Der gemeinsame Ordner ist eingerichtet.')
  const start = () => run(async () => {
    if (!chosen) return
    const path = chosen.ready && chosen.mountpoint ? chosen.mountpoint : (await invoke('setup.mount', { uuid: chosen.uuid })).path
    await share(path)
  })
  return (
    <div className="space-y-3" data-dual="off">
      {state.fastStartupAdvice && (
        <Note warn icon={<TriangleAlert size={16} className="mt-0.5 shrink-0 text-warn" />}>
          {state.fastStartupAdvice}
          <div className="mt-2"><Button variant="ghost" onClick={() => void run(async () => { await invoke('setup.fastStartupOff'); useStore.getState().notify('Der Schnellstart ist aus. Fahre Windows einmal ganz herunter, bevor du Linux startest.') })}>Schnellstart ausschalten</Button></div>
        </Note>
      )}
      {parts === null ? <div className="text-[12.5px] text-muted">Laufwerke werden gesucht …</div>
        : parts.length === 0 ? <Note icon={<Info size={16} className="mt-0.5 shrink-0 text-muted" />}>Keine passende Partition gefunden. Gebraucht wird eine mit NTFS oder exFAT und mindestens 2 GB, die nicht das Windows-Laufwerk C: ist. Wie du eine anlegst, steht in der Anleitung (docs/DUALBOOT.md).</Note>
          : <div role="radiogroup" aria-label="Partition für den gemeinsamen Ordner" className="space-y-1.5">{parts.map((p) => (
            <button key={p.uuid} role="radio" aria-checked={pick === p.uuid} data-part={p.name} onClick={() => { setPick(p.uuid); if (p.inUse) setCopy(true) }} className={`no-drag hairline flex w-full items-center gap-3 rounded-card px-4 py-3 text-left text-[13px] transition-colors ${pick === p.uuid ? 'bg-accent/10 ring-1 ring-accent' : 'bg-surface hover:bg-raised/60'}`}>
              <HardDrive size={16} className="shrink-0 text-muted" />
              <span className="min-w-0 flex-1"><span className="font-medium">{p.label ?? p.name}</span><span className="ml-2 font-mono text-[12px] text-muted">{p.name} · {p.fstype.toUpperCase()} · {gb(p.size_bytes)}</span></span>
              {p.inUse ? <span className="text-[12px] text-accent">Schon eingerichtet</span> : p.system ? <span className="text-[12px] text-warn">Windows-Laufwerk</span> : null}
            </button>
          ))}</div>}
      {chosen && (
        <div className="space-y-3">
          {chosen.system && <Note warn icon={<TriangleAlert size={16} className="mt-0.5 shrink-0 text-warn" />}>Auf dieser Partition liegt Windows selbst. Es geht, eine eigene Partition ist aber sicherer.</Note>}
          {!chosen.ready && state.os === 'linux' && <Note icon={<Info size={16} className="mt-0.5 shrink-0 text-muted" />}>TRM-Craft trägt die Partition in /etc/fstab ein, damit sie nach jedem Start da ist. Dafür fragt Linux einmal nach deinem Passwort. Vorher wird die Datei gesichert.</Note>}
          <label className="flex items-center gap-3 text-[13px]"><Switch label="Server mitnehmen" checked={copy} onChange={setCopy} />Vorhandene Server von diesem System mitnehmen</label>
          {busy ? <Progress /> : <Button data-dual-start onClick={() => void start()}>{chosen.inUse ? 'Gemeinsamen Ordner benutzen' : 'Gemeinsamen Ordner einrichten'}</Button>}
        </div>
      )}
    </div>
  )
}

export function ImportPanel() {
  const [list, setList] = useState<{ path: string; servers: string[] }[] | null>(null)
  const [busy, setBusy] = useState(false)
  useEffect(() => { invoke('setup.legacy').then(setList).catch(() => setList([])) }, [])
  const take = async (path: string) => {
    if (!window.confirm(`Server aus diesem Ordner übernehmen?\n\n${path}\n\nDie Dateien werden kopiert, das Original bleibt unverändert.`)) return
    setBusy(true)
    const r = await act(() => invoke('setup.import', { path }))
    setBusy(false)
    if (r) done(r, 'Die Daten sind übernommen.')
  }
  if (busy) return <Progress />
  return (
    <div className="space-y-2" data-import>
      {list?.map((l) => <div key={l.path} className="hairline flex items-center gap-3 rounded-card bg-surface px-4 py-3 text-[13px]"><div className="min-w-0 flex-1"><div className="font-medium">{l.servers.join(', ')}</div><div className="truncate font-mono text-[12px] text-muted">{l.path}</div></div><Button variant="ghost" onClick={() => void take(l.path)}>Übernehmen</Button></div>)}
      <div className="flex flex-wrap items-center gap-3"><Button variant="ghost" onClick={async () => { const p = await act(() => invoke('dialog.folder')); if (p) void take(p) }}>Ordner wählen …</Button><span className="text-[12.5px] text-muted">{list?.length === 0 ? 'Keine früheren Daten gefunden.' : ''} Der richtige Ordner enthält die Datei servers.json.</span></div>
    </div>
  )
}

/** Hinweise über der Seite: Daten der alten Version übernommen, gemeinsamer Ordner fehlt. */
export function SystemNotices() {
  const t = useT()
  const { state, load } = useSetup()
  if (!state) return null
  const m = state.migration
  const open = () => { useStore.getState().setSettingsSection('system'); useStore.getState().setPage('settings') }
  return (
    <>
      {m && (
        <div className="px-8 pt-6" data-migration><Note icon={<Info size={16} className="mt-0.5 shrink-0 text-accent" />}>
          <b>{t('sys.migrated')}</b> {t('sys.migrated.body', { n: m.servers, backup: m.backup })}{m.keys > 0 && ` ${t('sys.migrated.keys', { n: m.keys })}`}
          {m.lostKeys.length > 0 && <div className="mt-1 text-warn">{t('sys.migrated.lost', { names: m.lostKeys.join(', ') })}</div>}
          <div className="mt-2"><Button variant="ghost" onClick={async () => { await act(() => invoke('setup.migrationSeen')); void load() }}>{t('sys.ok')}</Button></div>
        </Note></div>
      )}
      {state.shared && !state.shared.active && (
        <div className="px-8 pt-6" data-shared-missing><Note warn icon={<TriangleAlert size={16} className="mt-0.5 shrink-0 text-warn" />}>
          {state.shared.mounted ? t('sys.shared.back') : t('sys.shared.missing', { path: state.shared.path })}
          <div className="mt-2 flex gap-2"><Button onClick={() => void invoke('app.relaunch')}>{t('sys.restart')}</Button><Button variant="ghost" onClick={open}>{t('sys.settings')}</Button></div>
        </Note></div>
      )}
    </>
  )
}
