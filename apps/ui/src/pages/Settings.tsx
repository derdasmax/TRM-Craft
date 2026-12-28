import type { LucideIcon } from 'lucide-react'
import { copyText } from '../lib/clipboard'
import { Bell, BookOpen, Coffee, Gauge, Globe, HardDrive, Info, Palette, RotateCcw, Search, Server, Settings2, ShieldCheck, Stethoscope, Wrench, X, Download, Undo2, Upload, Lightbulb, MonitorCog } from 'lucide-react'
import clsx from 'clsx'
import { Fragment, useEffect, useRef, useState, type ReactNode } from 'react'
import type { BenchResult, DeepPartial, ProblemDbInfo, Settings as AppSettings } from '@trm/core'
import { RemoteSection } from '../components/RemoteSection'
import { AutostartControl, DualBootPanel, ImportPanel, osLabel } from '../components/SystemSection'
import { SftpSection } from '../components/SftpSection'
import { CheckBox } from '../components/Check'
import { Logo } from '../components/Logo'
import { Wordmark } from '../components/Wordmark'
import { ActivePill, Button, IconButton, NumberField, Segmented, Switch } from '../components/ui'
import { accents } from '../lib/accents'
import { askConfirm } from '../lib/ask'
import { DiscordSection } from '../components/DiscordSection'
import { OffsiteSection } from '../components/OffsiteSection'
import { PhoneSection } from '../components/PhoneSection'
import { act } from '../lib/act'
import { onEvent, invoke } from '../lib/bridge'
import { captureFlickerReport } from '../lib/flickerReport'
import { useStore } from '../lib/store'
import { useT, type Key } from '../lib/i18n'
import { appVersion, dateTime, num } from '../lib/format'

type SectionId = 'allgemein' | 'system' | 'darstellung' | 'server' | 'java' | 'netzwerk' | 'backups' | 'sicherheit' | 'leistung' | 'updates' | 'meldungen' | 'assistent' | 'erweitert' | 'ueber'
const SECTIONS: { id: SectionId; label: string; icon: LucideIcon; keys: (keyof AppSettings)[] }[] = [
  { id: 'allgemein', label: 'Allgemein', icon: Settings2, keys: ['language', 'runInBackground'] },
  { id: 'system', label: 'System & Dual-Boot', icon: MonitorCog, keys: [] },
  { id: 'darstellung', label: 'Darstellung', icon: Palette, keys: ['theme', 'accent', 'ui'] },
  { id: 'server', label: 'Server-Standards', icon: Server, keys: [] },
  { id: 'java', label: 'Java', icon: Coffee, keys: [] },
  { id: 'netzwerk', label: 'Netzwerk & Fernzugriff', icon: Globe, keys: ['sftp', 'playit'] },
  { id: 'backups', label: 'Backups & Speicher', icon: HardDrive, keys: ['storage'] },
  { id: 'sicherheit', label: 'Sicherheit', icon: ShieldCheck, keys: ['security'] },
  { id: 'leistung', label: 'Leistung', icon: Gauge, keys: ['performance'] },
  { id: 'updates', label: 'Updates', icon: Download, keys: ['updates'] },
  { id: 'meldungen', label: 'Benachrichtigungen', icon: Bell, keys: ['notifications'] },
  { id: 'assistent', label: 'Error-Assistent', icon: Stethoscope, keys: ['assistant'] },
  { id: 'erweitert', label: 'Erweitert', icon: Wrench, keys: ['calmMode', 'hardwareAcceleration'] },
  { id: 'ueber', label: 'Über', icon: Info, keys: [] },
]

/** Wörter, die dieselbe Option meinen: Wer „RAM“ sucht, findet auch „Arbeitsspeicher“. */
const SYNONYMS: [string[], string[]][] = [
  [['ram', 'arbeitsspeicher', 'speicher', 'memory'], ['ram', 'arbeitsspeicher', 'memory']],
  [['festplatte', 'platte', 'disk', 'speicherplatz', 'ssd'], ['speicher', 'festplatte', 'aufräumen', 'backups']],
  [['dunkel', 'hell', 'theme', 'design', 'farbe', 'akzent', 'farben'], ['design', 'dunkel', 'hell', 'akzent', 'farbe']],
  [['animation', 'animationen', 'bewegung', 'flackern', 'ruckeln'], ['animationen', 'ruhige', 'flackern']],
  [['akku', 'laptop', 'batterie', 'strom'], ['akku', 'laptop']],
  [['internet', 'router', 'portfreigabe', 'tunnel', 'ftp', 'sftp', 'playit', 'tailscale', 'fernzugriff'], ['netzwerk', 'sftp', 'playit', 'tailscale', 'fernzugriff']],
  [['virus', 'malware', 'schadsoftware', 'mods', 'plugins', 'quarantäne', 'defender'], ['sicherheit', 'quarantäne', 'defender']],
  [['fehler', 'problem', 'crash', 'absturz', 'ki', 'assistent'], ['error', 'assistent', 'fehler']],
  [['sprache', 'language', 'deutsch', 'englisch'], ['sprache']],
  [['grafik', 'gpu', 'schwarz', 'bildschirm'], ['grafikbeschleunigung']],
  [['benachrichtigung', 'meldung', 'discord', 'webhook'], ['benachrichtigungen', 'discord']],
  [['version', 'update', 'aktualisieren', 'kanal', 'beta'], ['update', 'updates', 'version']],
  [['log', 'logs', 'protokoll', 'debug', 'devtools'], ['protokolle', 'logs', 'erweitert']],
]
const norm = (s: string) => s.toLowerCase().normalize('NFKD').replace(/[̀-ͯ]/g, '')
function matches(q: string, hay: string): boolean {
  const words = norm(q).split(/\s+/).filter(Boolean); const h = norm(hay)
  return words.every((w) => h.includes(w) || SYNONYMS.some(([a, b]) => a.some((x) => x.startsWith(w) || w.startsWith(x)) && b.some((x) => h.includes(norm(x)))))
}
function Mark({ text, q }: { text: string; q: string }) {
  const words = norm(q).split(/\s+/).filter((w) => w.length > 1)
  if (!words.length) return <>{text}</>
  const n = norm(text); const hits: [number, number][] = []
  for (const w of words) { let i = n.indexOf(w); while (i >= 0) { hits.push([i, i + w.length]); i = n.indexOf(w, i + w.length) } }
  if (!hits.length) return <>{text}</>
  hits.sort((a, b) => a[0] - b[0]); const out: ReactNode[] = []; let at = 0
  for (const [a, b] of hits) { if (a < at) continue; out.push(<Fragment key={a}>{text.slice(at, a)}<mark className="rounded bg-accent/30 px-0.5 text-fg">{text.slice(a, b)}</mark></Fragment>); at = b }
  out.push(<Fragment key="end">{text.slice(at)}</Fragment>)
  return <>{out}</>
}

/** Nimmt ein Tastenkürzel auf (Strg/Alt/Umschalt + Taste) und gibt es im Electron-Format zurück. */
function ShortcutField({ value, onChange }: { value: string; onChange: (v: string) => void }) {
  const [rec, setRec] = useState(false)
  const show = (v: string) => v.replace(/CommandOrControl/g, 'Strg').replace(/Shift/g, 'Umschalt')
  return (
    <div className="flex items-center gap-2">
      <button
        data-shortcut-field
        aria-label="Tastenkürzel ändern"
        onClick={() => setRec(true)} onBlur={() => setRec(false)}
        onKeyDown={(e) => {
          if (!rec) return
          e.preventDefault()
          if (e.key === 'Escape') return setRec(false)
          if (['Control', 'Shift', 'Alt', 'Meta'].includes(e.key)) return
          if (!(e.ctrlKey || e.altKey || e.metaKey)) return
          const key = e.key.length === 1 ? e.key.toUpperCase() : e.key.replace('Arrow', '')
          onChange([e.ctrlKey || e.metaKey ? 'CommandOrControl' : '', e.altKey ? 'Alt' : '', e.shiftKey ? 'Shift' : '', key].filter(Boolean).join('+')); setRec(false)
        }}
        className="field min-w-[150px] font-mono"
      >{rec ? 'Taste drücken …' : show(value) || 'Kein Kürzel'}</button>
      {value && <Button variant="ghost" onClick={() => onChange('')}>Entfernen</Button>}
    </div>
  )
}

interface Entry { id: string; section: SectionId; title: string; hint?: string; keywords?: string; expert?: boolean; recommended?: boolean; scope?: 'all' | 'server'; risky?: string; control: () => ReactNode; wide?: boolean }

// ---------- kleine Bausteine auf oberster Ebene ----------
function JavaList() {
  const [list, setList] = useState<{ major: number; path: string }[] | null>(null)
  const load = () => invoke('java.list').then(setList).catch(() => setList([]))
  useEffect(() => { void load() }, [])
  return (
    <div className="flex flex-col items-end gap-2">
      <div className="text-right text-[12.5px] text-muted" data-java="list">{list === null ? 'Wird geladen …' : list.length ? list.map((j) => `Java ${j.major}`).join(', ') : 'Noch keine Version geladen. TRM-Craft lädt sie beim ersten Start.'}</div>
      <Button variant="ghost" onClick={async () => { if (!(await askConfirm('Alle geladenen Java-Versionen löschen und beim nächsten Start neu laden?', { confirm: 'Reparieren' }))) return; const n = await act(() => invoke('java.repair')); if (n !== undefined) { useStore.getState().notify(`Java repariert (${n} Einträge entfernt).`); void load() } }}>Reparieren</Button>
    </div>
  )
}

function CurseKey() {
  const t = useT(); const notify = useStore((x) => x.notify)
  const [has, setHas] = useState(false); const [value, setValue] = useState('')
  useEffect(() => { invoke('secrets.has', 'curseforge').then(setHas).catch(() => {}) }, [])
  return (
    <div className="flex items-center gap-2">
      {has ? <><span className="text-[12.5px] text-accent">{t('int.set')}</span><Button variant="ghost" onClick={async () => { if (await act(async () => { await invoke('secrets.delete', 'curseforge'); return true })) setHas(false) }}>{t('int.remove')}</Button></>
        : <><input type="password" autoComplete="off" value={value} onChange={(e) => setValue(e.target.value)} aria-label={t('int.curseforge')} placeholder={t('int.notSet')} className="field w-44" />
          <Button disabled={!value.trim()} onClick={async () => { try { await invoke('secrets.set', { name: 'curseforge', value }); setValue(''); setHas(true) } catch (e) { notify(e instanceof Error ? e.message : String(e)) } }}>{t('int.save')}</Button></>}
    </div>
  )
}

function AiKey() {
  const notify = useStore((x) => x.notify)
  const [has, setHas] = useState(false); const [value, setValue] = useState('')
  useEffect(() => { invoke('secrets.has', 'anthropic').then(setHas).catch(() => {}) }, [])
  return (
    <div className="flex items-center gap-2">
      {has ? <><span className="text-[12.5px] text-accent">Schlüssel gespeichert</span><Button variant="ghost" onClick={async () => { if (await act(async () => { await invoke('secrets.delete', 'anthropic'); return true })) setHas(false) }}>Entfernen</Button></>
        : <><input type="password" autoComplete="off" value={value} onChange={(e) => setValue(e.target.value)} aria-label="API-Schlüssel der KI" placeholder="API-Schlüssel" className="field w-44" />
          <Button disabled={!value.trim()} onClick={async () => { try { await invoke('secrets.set', { name: 'anthropic', value }); setValue(''); setHas(true) } catch (e) { notify(e instanceof Error ? e.message : String(e)) } }}>Speichern</Button></>}
    </div>
  )
}

function DbInfo() {
  const [info, setInfo] = useState<ProblemDbInfo | null>(null); const notify = useStore((x) => x.notify)
  useEffect(() => { invoke('problems.db.info').then(setInfo).catch(() => {}) }, [])
  return (
    <div className="flex items-center gap-3"><span className="text-[12.5px] text-muted" data-db="info">{info ? `Version ${info.version} · ${info.count} Fehler · ${info.source}` : '…'}</span>
      <Button variant="ghost" onClick={async () => { const r = await act(() => invoke('problems.db.update')); if (r) { setInfo(r.info); notify(r.updated ? `Fehlerdatenbank aktualisiert (${r.info.version}).` : 'Die Fehlerdatenbank ist aktuell.') } }}>Aktualisieren</Button></div>
  )
}

function BenchPanel() {
  const [res, setRes] = useState<BenchResult | null>(null); const [hist, setHist] = useState<BenchResult[]>([])
  const [prog, setProg] = useState<{ step: string; percent: number } | null>(null); const [err, setErr] = useState<string | null>(null); const [network, setNetwork] = useState(true)
  const running = useStore((s) => Object.values(s.servers).some((v) => ['running', 'starting', 'stopping'].includes(v.status)))
  useEffect(() => { invoke('bench.history').then((h) => { setHist(h); setRes(h.at(-1) ?? null) }).catch(() => {}) }, [])
  useEffect(() => onEvent('bench.progress', setProg), [])
  const run = async () => { setErr(null); setProg({ step: 'Startet …', percent: 0 }); try { const r = await invoke('bench.run', { network }); setRes(r); setHist(await invoke('bench.history')) } catch (e) { setErr(e instanceof Error ? e.message : String(e)) } finally { setProg(null) } }
  const prev = hist.length > 1 ? hist.at(-2) : undefined
  return (
    <div className="w-full space-y-3" data-bench={prog ? 'running' : res ? 'done' : 'none'}>
      <div className="flex flex-wrap items-center gap-3">
        <Button onClick={() => void run()} disabled={!!prog || running} title={running ? 'Stoppe zuerst alle Server.' : undefined}>{prog ? 'Läuft …' : 'Benchmark starten'}</Button>
        <CheckBox className="!text-[13px] text-muted" checked={network} onChange={setNetwork}>Upload messen (sendet kurz Daten zu Cloudflare)</CheckBox>
        {running && <span className="text-[12.5px] text-warn">Gesperrt: Es laufen noch Server.</span>}
      </div>
      {prog && <div role="status"><div className="mb-1 text-[12.5px] text-muted">{prog.step}</div><div className="h-1.5 overflow-hidden rounded-full bg-line/10"><div className="h-full rounded-full bg-accent transition-[width] duration-300" style={{ width: `${prog.percent}%` }} /></div></div>}
      {err && <div className="rounded-card bg-[rgb(var(--danger-fill)/0.14)] p-3 text-[13px]" role="alert" data-state="error">{err}</div>}
      {res && !prog && (
        <div className="card space-y-2  p-4" data-bench-result>
          <div className="text-[15px] font-semibold">{res.summary}</div>
          <div className="text-[13px]">Empfohlener RAM: <b>{num(res.ramVanillaMb / 1024, 0)} GB</b> für Vanilla/Paper, <b>{num(res.ramModdedMb / 1024, 0)} GB</b> für Modpacks.</div>
          <div className="text-[13px] text-warn">{res.bottleneck}</div>
          <ul className="list-disc space-y-0.5 pl-5 text-[12.5px] text-muted">{res.advice.map((a, i) => <li key={i}>{a}</li>)}</ul>
          <div className="flex flex-wrap gap-x-5 gap-y-1 font-mono text-[12px] text-muted"><span>CPU 1 Kern: {Math.round(res.metrics.cpuSingle)}</span><span>CPU {res.metrics.cores} Kerne: {Math.round(res.metrics.cpuMulti)}</span><span>RAM {res.metrics.ramTotalGb.toFixed(0)} GB ({res.metrics.ramSpeed.toFixed(1)} GB/s)</span><span>Platte: {Math.round(res.metrics.diskWriteMBs)}/{Math.round(res.metrics.diskReadMBs)} MB/s</span><span>Upload: {res.metrics.uploadMbit === null ? 'nicht gemessen' : `${res.metrics.uploadMbit.toFixed(0)} Mbit/s`}</span>{res.metrics.pingMs !== null && <span>Ping playit: {res.metrics.pingMs} ms</span>}</div>
          <div className="text-[12.5px] text-muted" data-bench-score>Punkte: <b className="text-fg">{res.score}</b> von 100{prev ? ` (vorher ${prev.score}, ${res.score >= prev.score ? '+' : ''}${res.score - prev.score})` : ''}</div>
        </div>
      )}
      {hist.length > 1 && <details className="text-[12.5px] text-muted"><summary className="cursor-pointer">Verlauf ({hist.length} Messungen)</summary><ul className="mt-1 space-y-0.5 font-mono">{[...hist].reverse().map((h) => <li key={h.id}>{dateTime(h.at)} · {h.score} Punkte · {h.playersPlain[0]}–{h.playersPlain[1]} Spieler</li>)}</ul></details>}
    </div>
  )
}

// ---------- Seite ----------
interface Change { at: number; label: string; undo: () => void }
export function Settings() {
  const t = useT()
  const s = useStore((x) => x.settings)
  const info = useStore((x) => x.info)
  const rawUpdate = useStore((x) => x.update)
  const u = useStore((x) => x.updater)
  const notify = useStore((x) => x.notify)
  const wanted = useStore((x) => x.settingsSection)
  const setWanted = useStore((x) => x.setSettingsSection)
  const setPage = useStore((x) => x.setPage)
  const [section, setSection] = useState<SectionId>('allgemein')
  const [q, setQ] = useState('')
  const [changes, setChanges] = useState<Change[]>([])
  const [saved, setSaved] = useState<Change | null>(null)
  const [reporting, setReporting] = useState(false)
  const [hidden, setHidden] = useState<string[]>(() => { try { return JSON.parse(localStorage.getItem('trm-hidden-tips') ?? '[]') as string[] } catch { return [] } })
  const [hasBench, setHasBench] = useState(true)
  const nav = useRef<HTMLElement>(null)
  const expert = s.ui.expert
  useEffect(() => { if (wanted) { const hit = SECTIONS.find((x) => x.id === wanted); if (hit) setSection(hit.id); setWanted(null) } }, [wanted, setWanted])
  useEffect(() => { invoke('bench.history').then((h) => setHasBench(h.length > 0)).catch(() => {}) }, [])
  useEffect(() => { if (!saved) return; const x = setTimeout(() => setSaved(null), 8000); return () => clearTimeout(x) }, [saved])

  /** Speichert sofort und merkt sich den alten Wert für „Rückgängig“. */
  const change = (label: string, patch: DeepPartial<AppSettings>) => {
    const prev: Record<string, unknown> = {}
    for (const k of Object.keys(patch) as (keyof AppSettings)[]) { const old = s[k]; prev[k] = old && typeof old === 'object' && !Array.isArray(old) ? Object.fromEntries(Object.keys(patch[k] as object).map((kk) => [kk, (old as Record<string, unknown>)[kk]])) : old }
    void rawUpdate(patch)
    const c: Change = { at: Date.now(), label, undo: () => { void rawUpdate(prev as DeepPartial<AppSettings>); setSaved(null); notify('Rückgängig gemacht.') } }
    setChanges((l) => [c, ...l].slice(0, 20)); setSaved(c)
  }
  const risky = (msg: string, fn: () => void) => { void askConfirm(msg, { confirm: 'Weiter' }).then((ok) => { if (ok) fn() }) }

  const status = !u ? '' : u.phase === 'checking' ? t('upd.checking') : u.phase === 'available' ? t('upd.available', { v: u.version ?? '' }) : u.phase === 'downloading' ? `${t('upd.downloading', { v: u.version ?? '' })}` : t('upd.check')

  const windows = info?.platform !== 'linux'
  const scanner = windows ? 'Windows Defender' : 'ClamAV'
  const entries: Entry[] = [
    { id: 'sprache', section: 'allgemein', title: t('settings.language'), hint: 'Sprache der App.', keywords: 'deutsch englisch', scope: 'all', control: () => <Segmented id="lang" value={s.language} onChange={(language) => change('Sprache', { language })} options={[{ value: 'de', label: 'Deutsch' }, { value: 'en', label: 'English' }]} /> },
    { id: 'hintergrund', section: 'allgemein', title: t('settings.background'), hint: t('settings.background.hint'), keywords: 'tray taskleiste schließen', recommended: true, scope: 'all', control: () => <Switch label={t('settings.background')} checked={s.runInBackground} onChange={(runInBackground) => change('Im Hintergrund weiterlaufen', { runInBackground })} /> },
    { id: 'tray-kuerzel', section: 'allgemein', title: 'Tastenkürzel für die Schnellansicht', hint: 'Öffnet die kleine Schnellansicht über der Taskleiste, auch wenn TRM-Craft im Hintergrund läuft. Klicke ins Feld und drücke das neue Kürzel.', keywords: 'tray schnellansicht flyout tastatur shortcut hotkey', scope: 'all', control: () => <ShortcutField value={s.tray.shortcut} onChange={(shortcut) => change('Tastenkürzel', { tray: { shortcut } })} /> },
    { id: 'speicherort', section: 'allgemein', title: t('settings.dataDir'), hint: 'Hier liegen Server, Welten, Backups und Einstellungen. Sie bleiben bei Updates erhalten.', keywords: 'ordner pfad daten', expert: true, control: () => <span className="max-w-[300px] select-text truncate font-mono text-[12px] text-muted">{info?.dataDir}</span> },
    { id: 'autostart', section: 'system', title: 'Mit dem Computer starten', hint: windows ? 'TRM-Craft startet bei der Anmeldung im Hintergrund, Server mit „Autostart“ laufen dann von selbst an.' : 'Bei der Anmeldung: TRM-Craft startet im Hintergrund. Als Dienst: Die Server laufen schon vor der Anmeldung und auch ohne Fenster.', keywords: 'autostart hochfahren anmeldung dienst systemd hintergrund', control: () => <AutostartControl /> },
    { id: 'dualboot', section: 'system', title: 'Windows und Linux auf einem PC', hint: `Du bist gerade unter ${osLabel(windows ? 'windows' : 'linux')}. Mit einem gemeinsamen Ordner laufen dieselben Server unter beiden Systemen.`, keywords: 'dual boot dualboot partition wildos linux windows gemeinsam ordner schnellstart', wide: true, control: () => <DualBootPanel /> },
    { id: 'uebernahme', section: 'system', title: 'Frühere Daten übernehmen', hint: 'Holt Server aus einer anderen Installation, zum Beispiel vom Windows-Laufwerk. Vorhandene Server werden nie überschrieben.', keywords: 'import migration umzug electron alt', wide: true, control: () => <ImportPanel /> },
    { id: 'theme', section: 'darstellung', title: t('settings.theme'), hint: 'Dunkel, Hell oder wie das System. Du siehst die Änderung sofort.', keywords: 'dunkel hell system farbe', scope: 'all', control: () => <Segmented id="theme" value={s.theme} onChange={(theme) => change('Design', { theme })} options={(['dark', 'light', 'system'] as const).map((v) => ({ value: v, label: t(`settings.theme.${v}` as Key) }))} /> },
    { id: 'akzent', section: 'darstellung', title: t('settings.accent'), hint: 'Die Hauptfarbe der App.', keywords: 'farbe grün', scope: 'all', control: () => (
      <div className="no-drag flex gap-2" role="radiogroup" aria-label={t('settings.accent')}>{accents.map((a) => <button key={a} role="radio" aria-checked={s.accent === a} aria-label={t(`accent.${a}` as Key)} title={t(`accent.${a}` as Key)} data-accent={a} onClick={() => change('Akzentfarbe', { accent: a })} className={clsx('press h-7 w-7 rounded-full bg-accent', s.accent === a && 'ring-2 ring-fg ring-offset-2 ring-offset-bg')} />)}</div>) },
    { id: 'animationen', section: 'darstellung', title: 'Animationen', hint: 'Voll, reduziert oder ganz aus. „Aus“ hilft, wenn etwas ruckelt oder flackert.', keywords: 'bewegung flackern ruckeln', scope: 'all', control: () => <Segmented id="anim" value={s.ui.animations} onChange={(animations) => change('Animationen', { ui: { animations }, calmMode: animations === 'off' })} options={[{ value: 'full', label: 'Voll' }, { value: 'reduced', label: 'Reduziert' }, { value: 'off', label: 'Aus' }]} /> },
    { id: 'sidebar', section: 'darstellung', title: 'Seitenleiste', hint: 'Automatisch: groß im breiten Fenster, sonst eine schmale Leiste mit Symbolen. Strg+B oder ein Klick auf das Logo wechselt sofort.', keywords: 'sidebar leiste kompakt groß schmal breit menü', scope: 'all', control: () => <Segmented id="sidebar" label="Seitenleiste" value={s.ui.sidebar} onChange={(sidebar) => change('Seitenleiste', { ui: { sidebar } })} options={[{ value: 'auto', label: 'Automatisch' }, { value: 'large', label: 'Immer groß' }, { value: 'compact', label: 'Immer kompakt' }]} /> },
    { id: 'splash', section: 'darstellung', title: 'Startanimation', hint: 'Voll: das ganze Logo beim ersten Start und nach jedem Update, sonst kurz. Während sie läuft, lädt TRM-Craft schon. Ein Klick oder eine Taste überspringt sie.', keywords: 'splash intro logo start animation', scope: 'all', control: () => <Segmented id="splash" label="Startanimation" value={s.ui.splash} onChange={(splash) => change('Startanimation', { ui: { splash } })} options={[{ value: 'full', label: 'Voll' }, { value: 'short', label: 'Kurz' }, { value: 'off', label: 'Aus' }]} /> },
    { id: 'splash-sound', section: 'darstellung', title: 'Ton beim Start', hint: 'Ein leiser Ton, wenn das R erscheint.', keywords: 'sound klang intro', scope: 'all', control: () => <Switch label="Ton beim Start" checked={s.ui.splashSound} onChange={(splashSound) => change('Ton beim Start', { ui: { splashSound } })} /> },
    { id: 'kompakt', section: 'darstellung', title: 'Kompakt-Modus', hint: 'Engere Abstände, mehr Inhalt auf dem Bildschirm.', expert: true, scope: 'all', control: () => <Switch label="Kompakt-Modus" checked={s.ui.compact} onChange={(compact) => change('Kompakt-Modus', { ui: { compact } })} /> },
    { id: 'schrift', section: 'darstellung', title: 'Schriftgröße', hint: 'Macht Texte größer oder kleiner.', keywords: 'größe zoom lesbar', expert: true, scope: 'all', control: () => <Segmented id="font" value={String(s.ui.fontScale)} onChange={(v) => change('Schriftgröße', { ui: { fontScale: Number(v) } })} options={[{ value: '0.9', label: 'Klein' }, { value: '1', label: 'Normal' }, { value: '1.15', label: 'Groß' }]} /> },
    { id: 'server-info', section: 'server', title: 'Standardwerte für neue Server', hint: 'Der Assistent beim Erstellen schlägt RAM nach der Größe deines PCs vor. RAM, Neustart bei Absturz und Port stellst du pro Server in dessen Einstellungen ein.', control: () => <Button variant="ghost" onClick={() => useStore.getState().setWizard(true)}>Server erstellen</Button> },
    { id: 'java', section: 'java', title: 'Installierte Java-Versionen', hint: 'TRM-Craft lädt für jeden Server die passende Java-Version automatisch. Bei Fehlern hilft „Reparieren“.', keywords: 'jdk jre laufzeit', recommended: true, control: () => <JavaList /> },
    { id: 'share-port', section: 'netzwerk', title: 'Modpack-Links im Heimnetz', hint: 'Über diesen Port laden Freunde im selben Netzwerk dein Modpack. Er liefert nur geteilte Modpacks aus, sonst nichts.', keywords: 'modpack freunde link teilen port', expert: true, scope: 'all', control: () => <div className="flex items-center gap-3">{s.share.enabled && <NumberField min={1024} max={65535} value={s.share.port} onCommit={(port) => change('Modpack-Port', { share: { port } })} label="Port für Modpack-Links" className="w-24" />}<Switch label="Modpack-Links im Heimnetz" checked={s.share.enabled} onChange={(enabled) => change('Modpack-Links', { share: { enabled } })} /></div> },
    { id: 'curse', section: 'netzwerk', title: t('int.curseforge'), hint: t('int.curseforge.hint'), keywords: 'schlüssel key mods curseforge', expert: true, control: () => <CurseKey /> },
    { id: 'zweites-ziel', section: 'backups', title: 'Zweites Backup-Ziel', hint: 'Verschlüsselte Kopie aller Backups auf USB-Stick, externer Festplatte, im Netzwerk oder online.', keywords: 'extern offsite cloud nextcloud webdav s3 usb nas verschlüsselt wiederherstellen neuer pc', recommended: true, scope: 'all', wide: true, control: () => <OffsiteSection /> },
    { id: 'storage-link', section: 'backups', title: 'Speicher-Aufräumer', hint: 'Zeigt, was Platz belegt (Welten, Backups, Java, Logs), und räumt mit Vorschau und Papierkorb auf.', keywords: 'festplatte aufräumen löschen platz', recommended: true, control: () => <Button onClick={() => setPage('storage')}>Öffnen</Button> },
    { id: 'autoclean', section: 'backups', title: 'Automatisch aufräumen', hint: 'Täglich nur Sicheres (alte Backups, Logs, Cache). Alles geht zuerst in den Papierkorb.', keywords: 'aufräumen zeitplan', risky: 'Täglich automatisch aufräumen? Aufgeräumtes liegt 7 Tage im Papierkorb. Aktive Welten und das neueste Backup bleiben immer.', scope: 'all', control: () => <Switch label="Automatisch aufräumen" checked={s.storage.autoCleanup} onChange={(v) => (v ? risky('Täglich automatisch aufräumen? Aufgeräumtes liegt 7 Tage im Papierkorb. Aktive Welten und das neueste Backup bleiben immer.', () => change('Automatisch aufräumen', { storage: { autoCleanup: v } })) : change('Automatisch aufräumen', { storage: { autoCleanup: v } }))} /> },
    { id: 'maxage', section: 'backups', title: 'Logs und Crash-Reports aufräumen nach', hint: 'Ältere Dateien gelten als aufräumbar.', expert: true, scope: 'all', control: () => <Segmented id="age" value={String(s.storage.maxAgeDays)} onChange={(v) => change('Aufräum-Alter', { storage: { maxAgeDays: Number(v) } })} options={[{ value: '7', label: '7 Tage' }, { value: '14', label: '14 Tage' }, { value: '30', label: '30 Tage' }]} /> },
    { id: 'sec-quarantine', section: 'sicherheit', title: 'Gefährliche Mods automatisch isolieren', hint: 'Als verdächtig erkannte Mods und Plugins kommen in die Quarantäne und werden nicht geladen.', keywords: 'malware virus schadsoftware', recommended: true, scope: 'all', control: () => <Switch label="Gefährliche Mods automatisch isolieren" checked={s.security.autoQuarantine} onChange={(v) => (v ? change('Quarantäne', { security: { autoQuarantine: v } }) : risky('Verdächtige Dateien nicht mehr automatisch isolieren? Sie würden geladen.', () => change('Quarantäne', { security: { autoQuarantine: v } })))} /> },
    { id: 'sec-defender', section: 'sicherheit', title: `${scanner} zusätzlich prüfen lassen`, hint: windows ? 'Jede neue Datei wird zusätzlich von Windows Defender geprüft. Dauert etwas länger.' : 'Jede neue Datei wird zusätzlich von ClamAV geprüft, wenn es installiert ist (Paket „clamav“). Dauert etwas länger.', keywords: 'virenscanner antivirus defender clamav', expert: true, scope: 'all', control: () => <Switch label={`${scanner} zusätzlich`} checked={s.security.defender} onChange={(v) => { change('Windows Defender', { security: { defender: v } }); notify('Wirkt nach einem Neustart der App.') }} /> },
    { id: 'sec-link', section: 'sicherheit', title: 'Sicherheits-Übersicht', hint: 'Ampel für jede Mod und jedes Plugin, Quarantäne und Freigabe. Der Check ist eine Hilfe, keine Garantie.', control: () => <Button onClick={() => setPage('security')}>Öffnen</Button> },
    { id: 'sec-sftp', section: 'sicherheit', title: 'SFTP-Login-Sperre', hint: 'Nach 5 falschen Anmeldungen ist ein Benutzer 15 Minuten gesperrt. Den Verlauf siehst du im SFTP-Bereich unter „Netzwerk & Fernzugriff“.', expert: true, control: () => <Button variant="ghost" onClick={() => setSection('netzwerk')}>Zum SFTP-Bereich</Button> },
    { id: 'bench', section: 'leistung', title: 'Benchmark', hint: 'Misst Prozessor, RAM, Festplatte und Upload und sagt dir, wie viele Spieler dein PC schafft. Läuft nur auf Knopfdruck, ca. 1 Minute.', keywords: 'test geschwindigkeit leistung spieler', recommended: true, wide: true, control: () => <BenchPanel /> },
    { id: 'laptop', section: 'leistung', title: 'Laptop-Modus', hint: 'Was passiert, wenn der Laptop auf Akku wechselt: nichts, warnen oder die Server sicher stoppen.', keywords: 'akku batterie strom', scope: 'all', control: () => <Segmented id="laptop" value={s.performance.laptopMode} onChange={(laptopMode) => (laptopMode === 'stop' ? risky('Server beim Wechsel auf Akku nach einer 30-Sekunden-Warnung stoppen?', () => change('Laptop-Modus', { performance: { laptopMode } })) : change('Laptop-Modus', { performance: { laptopMode } }))} options={[{ value: 'off', label: 'Aus' }, { value: 'warn', label: 'Warnen' }, { value: 'stop', label: 'Stoppen' }]} /> },
    { id: 'upd', section: 'updates', title: status || t('upd.check'), hint: u?.rolledBackFrom ? t('upd.rolledBack', { v: appVersion(u.rolledBackFrom) }) : 'Neue Versionen, Verlauf und Zurückrollen findest du im Update-Center.', keywords: 'aktualisieren version kanal nacht', control: () => <Button variant="ghost" onClick={() => setPage('updates')}>{t('uc.open')}</Button> },
    { id: 'notif', section: 'meldungen', title: t('settings.notifications'), hint: `${windows ? 'Windows' : 'Der Desktop'} meldet dir Abstürze, Updates und Probleme.`, keywords: 'benachrichtigung meldung', recommended: true, scope: 'all', control: () => <Switch label={t('settings.notifications')} checked={s.notifications.desktop} onChange={(desktop) => change('Benachrichtigungen', { notifications: { desktop } })} /> },
    { id: 'discord-bot', section: 'meldungen', title: 'Discord-Bot', hint: 'Status, Spieler und Adresse abfragen, Server starten und stoppen, Live-Status und Chat-Brücke.', keywords: 'discord bot token rolle kanal chat brücke status', scope: 'all', wide: true, control: () => <DiscordSection /> },
    { id: 'handy', section: 'meldungen', title: 'Meldungen aufs Handy', hint: 'Abstürze, Freunde online, Probleme und Updates direkt aufs Handy.', keywords: 'handy telefon smartphone push ntfy ruhezeit nachts benachrichtigung', recommended: true, scope: 'all', wide: true, control: () => <PhoneSection /> },
    { id: 'discord', section: 'meldungen', title: 'Discord-Meldungen', hint: 'Den Discord-Webhook und was gemeldet wird (Beitritte, Abstürze) stellst du pro Server unter „Einstellungen → Benachrichtigungen“ ein.', keywords: 'webhook chat', expert: true, control: () => <Button variant="ghost" onClick={() => useStore.getState().navTab('settings')}>Zu den Server-Einstellungen</Button> },
    { id: 'autofix', section: 'assistent', title: 'Automatisch beheben', hint: 'Fragen (Standard): Du bestätigst jede Lösung. Immer: Nur sichere Lösungen (RAM, Java, Sperrdateien) laufen allein. Nie: Du bekommst nur Hinweise.', keywords: 'fehler problem lösen', recommended: true, scope: 'all', control: () => <Segmented id="autofix" value={s.assistant.autoFix} onChange={(autoFix) => change('Automatisch beheben', { assistant: { autoFix } })} options={[{ value: 'ask', label: 'Fragen' }, { value: 'always', label: 'Immer' }, { value: 'never', label: 'Nie' }]} /> },
    { id: 'db', section: 'assistent', title: 'Fehlerdatenbank', hint: 'Wird ohne App-Update erneuert, damit neue Fehler erkannt werden.', keywords: 'aktualisieren erkennen', control: () => <DbInfo /> },
    { id: 'ai', section: 'assistent', title: 'KI-Erklärung für unbekannte Fehler', hint: 'Standardmäßig aus. Wenn an, wird das Log (ohne Namen, IPs, Pfade) an eine KI-Schnittstelle mit deinem eigenen Schlüssel geschickt.', keywords: 'ki künstliche intelligenz claude anthropic', expert: true, scope: 'all', control: () => <div className="flex flex-col items-end gap-2"><Switch label="KI-Erklärung" checked={s.assistant.ai} onChange={(v) => (v ? risky('Unbekannte Fehler von einer KI erklären lassen? Dafür wird ein bereinigter Log-Ausschnitt an eine Online-Schnittstelle gesendet. Du brauchst einen eigenen API-Schlüssel.', () => change('KI-Erklärung', { assistant: { ai: v } })) : change('KI-Erklärung', { assistant: { ai: v } }))} />{s.assistant.ai && <AiKey />}</div> },
    { id: 'calm', section: 'erweitert', title: t('settings.calm'), hint: t('settings.calm.hint'), keywords: 'flackern animationen ruckeln debug', expert: false, scope: 'all', control: () => <Switch label={t('settings.calm')} checked={s.calmMode} onChange={(calmMode) => change('Ruhige Darstellung', { calmMode })} /> },
    { id: 'gpu', section: 'erweitert', title: t('settings.gpu'), hint: t('settings.gpu.hint'), keywords: 'grafik schwarz bildschirm gpu', expert: true, risky: 'x', control: () => <div className="flex items-center gap-3"><Switch label={t('settings.gpu')} checked={s.hardwareAcceleration} onChange={(v) => risky('Grafikbeschleunigung ändern? Die App muss danach neu starten.', () => change('Grafikbeschleunigung', { hardwareAcceleration: v }))} /><Button variant="ghost" onClick={() => void act(() => invoke('app.relaunch'))}>{t('settings.restart')}</Button></div> },
    { id: 'report', section: 'erweitert', title: t('settings.report'), hint: t('settings.report.hint'), keywords: 'debug flackern', expert: true, control: () => <Button variant="ghost" disabled={reporting} onClick={async () => { setReporting(true); try { await copyText(await captureFlickerReport()); notify(t('settings.report.done')) } catch { notify(t('settings.report.fail')) } finally { setReporting(false) } }}>{reporting ? t('settings.report.running') : t('settings.report.start')}</Button> },
    { id: 'logs', section: 'erweitert', title: 'Protokolle', hint: 'Fehlerprotokolle (main.log, renderer.log) für die Fehlersuche. Entwicklerwerkzeuge öffnest du mit Strg+Umschalt+I.', keywords: 'log debug devtools', control: () => <Button variant="ghost" onClick={() => void act(() => invoke('app.openLogs'))}>Protokolle öffnen</Button> },
    { id: 'reset-all', section: 'erweitert', title: 'App-Einstellungen zurücksetzen', hint: 'Setzt nur Einstellungen zurück. Server, Welten und Backups bleiben unberührt.', keywords: 'standard zurücksetzen', expert: true, control: () => <Button variant="danger" onClick={() => risky('Alle App-Einstellungen auf Standard zurücksetzen? Server, Welten und Backups bleiben erhalten.', () => void act(() => invoke('settings.reset', ['language', 'theme', 'accent', 'calmMode', 'hardwareAcceleration', 'runInBackground', 'notifications', 'ui', 'storage', 'security', 'performance', 'assistant', 'updates', 'sftp', 'playit']).then(() => notify('Einstellungen zurückgesetzt.'))))}>Zurücksetzen</Button> },
    { id: 'version', section: 'ueber', title: t('settings.version'), hint: 'Was neu ist, siehst du im Update-Center unter „Verlauf“.', keywords: 'changelog lizenz', control: () => <div className="flex items-center gap-3"><span className="font-mono text-[13px] text-muted">{info?.version}</span><Button variant="ghost" onClick={() => setPage('updates')}>Was ist neu?</Button></div> },
    { id: 'licenses', section: 'ueber', title: 'Lizenzen und Hinweise', hint: 'TRM-Craft ist kein Produkt von Mojang oder Microsoft. Minecraft ist eine Marke von Mojang Synergies AB.', keywords: 'lizenz rechtliches', control: () => <Button variant="ghost" onClick={() => void act(() => invoke('shell.openExternal', 'https://github.com/derdasmax/TRM-Craft'))}>GitHub</Button> },
  ]

  const query = q.trim()
  const visible = entries.filter((e) => expert || !e.expert || !!query)
  const shown = query ? visible.filter((e) => matches(query, `${e.title} ${e.hint ?? ''} ${e.keywords ?? ''} ${SECTIONS.find((x) => x.id === e.section)?.label ?? ''}`)) : visible.filter((e) => e.section === section)
  const tips = [
    !hasBench && !hidden.includes('bench') && { id: 'bench', text: 'Du hast noch nie einen Benchmark gemacht. Er zeigt, wie viele Spieler dein PC schafft.', label: 'Zum Benchmark', go: () => { setQ(''); setSection('leistung') } },
    !s.storage.autoCleanup && !hidden.includes('clean') && { id: 'clean', text: 'Aufräumen kostet dich keine Arbeit: TRM-Craft kann alte Backups und Logs täglich über den Papierkorb entfernen.', label: 'Einschalten', go: () => risky('Täglich automatisch aufräumen? Aufgeräumtes liegt 7 Tage im Papierkorb. Aktive Welten und das neueste Backup bleiben immer.', () => { change('Automatisch aufräumen', { storage: { autoCleanup: true } }); hideTip('clean') }) },
    s.assistant.autoFix === 'never' && !hidden.includes('fix') && { id: 'fix', text: 'Der Error-Assistent gibt dir nur Hinweise. Mit „Fragen“ bietet er Lösungen mit einem Klick an.', label: 'Auf „Fragen“ stellen', go: () => change('Automatisch beheben', { assistant: { autoFix: 'ask' } }) },
  ].filter(Boolean) as { id: string; text: string; label: string; go: () => void }[]
  const hideTip = (id: string) => setHidden((h) => { const n = [...h, id]; try { localStorage.setItem('trm-hidden-tips', JSON.stringify(n)) } catch { /* ignorieren */ } return n })
  const sec = SECTIONS.find((x) => x.id === section)!
  const exportIt = async () => { const dest = await act(() => invoke('dialog.save', { defaultName: 'trm-craft-einstellungen.json' })); if (dest) await act(async () => { await invoke('settings.export', dest); notify('Einstellungen exportiert (ohne Passwörter und Schlüssel).'); return true }) }
  const importIt = async () => { const src = await act(() => invoke('dialog.open', { filters: [{ name: 'JSON', extensions: ['json'] }] })); if (src && (await askConfirm('Einstellungen aus der Datei übernehmen? Deine aktuellen werden überschrieben.', { confirm: 'Übernehmen' }))) await act(async () => { await invoke('settings.import', src); notify('Einstellungen importiert.'); return true }) }

  return (
    <div className="page-pad mx-auto grid max-w-[1120px] gap-x-9 c-md:grid-cols-[212px_minmax(0,1fr)]" data-settings>
      <div className="min-w-0"><nav ref={nav} aria-label="Einstellungen" className="no-bar relative -mx-1 mb-5 flex gap-0.5 overflow-x-auto px-1 c-md:sticky c-md:top-[76px] c-md:mb-0 c-md:flex-col c-md:overflow-visible">
        <ActivePill host={nav} active={query ? '' : section} className="rounded-[11px] bg-accent/[0.14]" />
        {SECTIONS.map((x) => <button key={x.id} onClick={() => { setQ(''); setSection(x.id) }} data-section={x.id} aria-current={!query && section === x.id ? 'page' : undefined} className={clsx('no-drag relative flex h-9 shrink-0 items-center gap-2.5 whitespace-nowrap rounded-[11px] px-3 text-left text-[13px]', !query && section === x.id ? 'font-semibold text-accent' : 'font-medium text-dim hover:text-fg')}><x.icon size={16} strokeWidth={1.8} className="shrink-0" /><span className="truncate">{x.label}</span></button>)}
      </nav></div>
      <div className="min-w-0">
        <div className="mb-5 flex flex-wrap items-center gap-3">
          <h1 className="t-title mr-auto">{query ? 'Suchergebnisse' : sec.label}</h1>
          <label className="field relative flex w-64 items-center !rounded-full !px-0"><Search size={14} className="absolute left-3.5 text-muted" /><input value={q} onChange={(e) => setQ(e.target.value)} aria-label="Einstellungen durchsuchen" placeholder="Einstellungen suchen" className="field-bare h-full w-full bg-transparent pl-9 pr-9 text-[13px] outline-none" />{q && <IconButton label="Suche löschen" icon={X} size={26} className="absolute right-1" onClick={() => setQ('')} />}</label>
          <Segmented id="expert" label="Ansicht" value={expert ? 'expert' : 'simple'} onChange={(v) => change('Ansicht', { ui: { expert: v === 'expert' } })} options={[{ value: 'simple', label: 'Einfach' }, { value: 'expert', label: 'Experte' }]} />
        </div>
        {!query && section === 'ueber' && <div className="card mb-5 flex flex-col items-center px-6 py-10 text-center" data-about>
          <Logo size={92} id="about" />
          <h2 className="mt-5 text-[30px] font-bold leading-tight tracking-[-0.025em]">TRM-Craft</h2>
          <p className="mt-1 font-mono text-[13px] text-muted">{info?.version}</p>
          <p className="mt-6 text-[13px] text-muted">ein Teil von</p>
          <Wordmark className="mt-2 h-[22px]" />
        </div>}
        {saved && <div className="mb-4 flex items-center gap-3 rounded-tile bg-accent/[0.12] px-4 py-2.5 text-[13px]" role="status" data-saved><span className="text-accent">✓ Gespeichert</span><span className="text-muted">{saved.label}</span><button onClick={saved.undo} className="no-drag ml-auto inline-flex items-center gap-1.5 text-accent hover:underline"><Undo2 size={13} />Rückgängig</button></div>}
        {!query && tips.length > 0 && <div className="mb-5 space-y-2" data-tips>{tips.map((tp) => <div key={tp.id} className="card flex items-center gap-3 px-5 py-3.5 text-[13px]"><Lightbulb size={16} className="shrink-0 text-warn" /><span className="flex-1">{tp.text}</span><Button variant="ghost" size="sm" className="!h-8" onClick={tp.go}>{tp.label}</Button><button aria-label="Hinweis ausblenden" onClick={() => hideTip(tp.id)} className="no-drag text-muted hover:text-fg"><X size={14} /></button></div>)}</div>}
        {query && shown.length === 0 && <div className="empty px-6 py-12 text-center text-[13px] text-muted" data-empty="settings">Dazu gibt es keine Einstellung. Probiere ein anderes Wort, zum Beispiel „Speicher“ oder „Design“.</div>}
        {shown.length > 0 && <div className="card divide-y divide-line/[0.06] px-5 py-1">
          {shown.map((e) => (
            <div key={e.id} data-setting={e.id} className={clsx(e.wide ? 'py-4' : 'flex flex-wrap items-center justify-between gap-x-6 gap-y-2.5 py-3.5')}>
              <div className={clsx('min-w-0', e.wide ? 'mb-3' : 'min-w-[220px] flex-1 basis-[280px]')}>
                <div className="flex flex-wrap items-center gap-2 text-[13.5px] font-medium"><Mark text={e.title} q={query} />{e.recommended && <span className="rounded-full bg-accent/15 px-2 py-0.5 text-[11px] font-medium text-accent">Empfohlen</span>}{e.scope === 'all' && <span title="Gilt für alle Server" className="text-muted"><Globe size={12} /></span>}{query && <span className="text-[11px] font-normal text-muted">· {SECTIONS.find((x) => x.id === e.section)?.label}</span>}{e.expert && <span className="text-[10.5px] font-normal text-muted">Experte</span>}</div>
                {e.hint && <div className="mt-0.5 text-[12.5px] text-muted"><Mark text={e.hint} q={query} /></div>}
              </div>
              {e.control()}
            </div>
          ))}
        </div>}
        {!query && section === 'netzwerk' && <div className="mt-6"><SftpSection /><RemoteSection /></div>}
        {!query && sec.keys.length > 0 && (
          <div className="mt-8 flex flex-wrap items-center gap-2 border-t border-line/[0.08] pt-4">
            <Button variant="ghost" onClick={() => risky(`„${sec.label}“ auf Standard zurücksetzen?`, () => void act(() => invoke('settings.reset', sec.keys as string[]).then(() => notify(`„${sec.label}“ wurde zurückgesetzt.`))))}><RotateCcw size={14} />Auf Standard zurücksetzen</Button>
            <span className="text-[12px] text-muted">Gilt nur für diesen Bereich.</span>
          </div>
        )}
        <div className="mt-8 flex flex-wrap items-center gap-2 border-t border-line/[0.08] pt-4">
          <Button variant="ghost" onClick={() => void exportIt()}><Upload size={14} />Einstellungen exportieren</Button>
          <Button variant="ghost" onClick={() => void importIt()}><Download size={14} />Importieren</Button>
          <span className="text-[12px] text-muted">Ohne Passwörter und Schlüssel, z. B. für einen neuen PC.</span>
        </div>
        {changes.length > 0 && <details className="mt-4 text-[12.5px] text-muted" data-history><summary className="cursor-pointer"><BookOpen size={12} className="mr-1 inline" />Änderungsverlauf ({changes.length})</summary><ul className="mt-2 space-y-1">{changes.map((c, i) => <li key={i} className="flex gap-3"><span className="font-mono">{new Date(c.at).toLocaleTimeString()}</span><span>{c.label}</span></li>)}</ul></details>}
      </div>
    </div>
  )
}
