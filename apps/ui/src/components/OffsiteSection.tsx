import clsx from 'clsx'
import { Cloud, Copy, FolderOpen, KeyRound, ShieldCheck, Usb } from 'lucide-react'
import { useCallback, useEffect, useState } from 'react'
import type { AppEvents, OffsiteSnapshot, OffsiteState } from '@trm/core'
import { act } from '../lib/act'
import { askConfirm } from '../lib/ask'
import { invoke, onEvent } from '../lib/bridge'
import { copyText } from '../lib/clipboard'
import { useDuo } from '../lib/duo'
import { dateTime, fileSize } from '../lib/format'
import { useLive } from '../lib/live'
import { useLoad } from '../lib/load'
import { useServerIds } from '../lib/servers'
import { useStore } from '../lib/store'
import { Bar } from './Bar'
import { Guide } from './Guide'
import { LoadState } from './LoadState'
import { SecretField } from './SecretField'
import { Button, Dialog, NumberField, Row, Segmented, Switch } from './ui'

type Kind = 'none' | 'folder' | 'webdav' | 's3'

export function useOffsite(what: string) {
  const pick = useCallback((p: AppEvents['offsite.state']) => p, [])
  return useLive(() => invoke('offsite.state'), [], 'offsite.state', pick, what)
}

/** Zeigt den Schlüssel genau dann, wenn man ihn aufschreiben muss. */
function KeyDialog({ value, onClose, first }: { value: string; onClose: () => void; first: boolean }) {
  const l = useDuo()
  const notify = useStore((s) => s.notify)
  const [ok, setOk] = useState(!first)
  return (
    <Dialog label={l('Wiederherstellungs-Schlüssel', 'Recovery key')} onClose={onClose} locked={!ok} width={480}>
      <div className="min-h-0 overflow-y-auto p-7">
      <h2 className="t-head pr-10">{l('Schreibe diesen Schlüssel auf', 'Write this key down')}</h2>
      <p className="mt-2 text-[13.5px] leading-relaxed text-dim">{l('Damit kommst du auch auf einem neuen PC an deine Backups. Ohne ihn kann niemand sie öffnen, auch TRM-Craft nicht. Bewahre ihn nicht auf diesem PC auf.', 'It opens your backups on a new PC too. Without it nobody can open them, not even TRM-Craft. Do not keep it on this PC.')}</p>
      <div className="my-5 select-all break-words rounded-tile bg-line/[0.06] px-4 py-4 text-center font-mono text-[17px] font-semibold tracking-[0.02em]" data-offsite-key>{value}</div>
      {first && <label className="mb-5 flex items-center justify-between gap-4 text-[13.5px]"><span>{l('Ich habe den Schlüssel sicher notiert', 'I have stored the key safely')}</span><Switch label={l('Schlüssel notiert', 'Key stored')} checked={ok} onChange={setOk} /></label>}
      <div className="flex justify-end gap-2"><Button variant="ghost" onClick={() => { copyText(value).then(() => notify(l('Kopiert.', 'Copied.')), () => notify(l('Kopieren ging nicht.', 'Could not copy.'))) }}><Copy size={14} />{l('Kopieren', 'Copy')}</Button><Button disabled={!ok} onClick={onClose}>{l('Fertig', 'Done')}</Button></div>
      </div>
    </Dialog>
  )
}

/** Stand der Sicherung: was gerade läuft, wann es zuletzt klappte, was schiefging. */
export function OffsiteStatus({ s }: { s: OffsiteState }) {
  const l = useDuo()
  if (s.job) return <div className="space-y-2" role="status"><div className="flex items-center justify-between gap-3 text-[13px]"><span className="min-w-0 truncate">{s.job.label}{s.job.percent !== null ? ` ${Math.round(s.job.percent)} %` : ''}</span><Button size="sm" variant="plain" onClick={() => void act(() => invoke('offsite.cancel'))}>{l('Abbrechen', 'Cancel')}</Button></div><Bar value={s.job.percent} label={s.job.label} /></div>
  return (
    <div className="text-[13px]" role="status">
      <span className="text-dim">{s.lastOk ? `${l('Zuletzt gesichert', 'Last backup')}: ${dateTime(s.lastOk)}${s.sent ? ` · ${fileSize(s.sent)} ${l('übertragen', 'transferred')}` : ''}` : l('Noch nichts gesichert.', 'Nothing backed up yet.')}</span>
      {s.checked > 0 && !s.checkError && <span className="text-muted"> · {l('geprüft', 'verified')} {dateTime(s.checked)}</span>}
      {(s.error || s.checkError) && <p className="mt-1.5 rounded-[12px] bg-[rgb(var(--danger-fill)/0.14)] px-3 py-2 text-danger">{s.error ?? s.checkError}</p>}
    </div>
  )
}

/** Einstellungen für das zweite Backup-Ziel. */
export function OffsiteSection() {
  const l = useDuo()
  const saved = useStore((x) => x.settings.offsite)
  const servers = useStore((x) => x.servers)
  const ids = useServerIds()
  const update = useStore((x) => x.update)
  const notify = useStore((x) => x.notify)
  const q = useOffsite(l('Backup-Ziel laden', 'Loading backup target'))
  const [kind, setKind] = useState<Kind>(saved.kind)
  const [f, setF] = useState({ path: saved.path, url: saved.url, user: saved.user, bucket: saved.bucket, region: saved.region })
  const [busy, setBusy] = useState(false)
  const [needKey, setNeedKey] = useState(false)
  const [key, setKey] = useState('')
  const [show, setShow] = useState<{ key: string; first: boolean } | null>(null)
  if (!q.data) return <LoadState q={q} />
  const st = q.data
  const same = kind === saved.kind && (['path', 'url', 'user', 'bucket', 'region'] as const).every((k) => f[k] === saved[k])
  const live = st.ready && same
  const complete = kind === 'folder' ? !!f.path : kind === 'webdav' ? /^https?:\/\/\S+$/.test(f.url) : kind === 's3' ? /^https?:\/\/\S+$/.test(f.url) && !!f.bucket && !!f.user : false
  const connect = async (given?: string) => {
    setBusy(true)
    const ok = same || (await act(async () => { await update({ offsite: { kind, ...f } }); return true }))
    const r = ok ? await act(() => invoke('offsite.connect', given ? { key: given } : {})) : undefined
    setBusy(false)
    if (!r) return
    if (r.needKey) { setNeedKey(true); return }
    setNeedKey(false); setKey(''); q.reload()
    if (r.newKey) setShow({ key: r.newKey, first: true })
    else notify(l('Verbunden. Vorhandene Sicherungen sind wieder da.', 'Connected. Existing backups are back.'))
  }
  const off = async () => { if (await askConfirm(l('Zweites Ziel trennen? Die Sicherungen dort bleiben liegen.', 'Disconnect the second target? The backups there stay.'), { confirm: l('Trennen', 'Disconnect') })) { setKind('none'); void update({ offsite: { kind: 'none' } }) } }
  const input = (k: keyof typeof f, label: string, ph: string, cls = 'w-72') => <Row title={label}><input value={f[k]} onChange={(e) => setF((o) => ({ ...o, [k]: e.target.value.trim() }))} placeholder={ph} aria-label={label} className={clsx('field max-w-full', cls)} /></Row>
  return (
    <div className="space-y-4" data-offsite={live ? 'ready' : kind}>
      <Segmented id="offkind" label={l('Ziel', 'Target')} value={kind} onChange={(v) => { if (v === 'none' && saved.kind !== 'none') void off(); else { setKind(v); setNeedKey(false) } }} options={[{ value: 'none', label: l('Aus', 'Off') }, { value: 'folder', label: l('Festplatte', 'Drive') }, { value: 'webdav', label: 'WebDAV' }, { value: 's3', label: 'S3' }]} />
      {kind === 'none' ? <p className="text-[13px] leading-relaxed text-muted">{l('Geht dieser PC kaputt, sind auch die Backups darauf weg. Ein zweites Ziel schützt davor: ein USB-Stick, eine externe Festplatte, ein Netzwerkordner oder ein Online-Speicher.', 'If this PC breaks, the backups on it are gone too. A second target protects you: a USB stick, an external drive, a network folder or online storage.')}</p> : <>
        <div className="divide-y divide-line/[0.06]">
          {kind === 'folder' && <Row title={l('Ordner', 'Folder')} hint={l('Auf einer anderen Festplatte, einem USB-Stick oder im Netzwerk.', 'On another drive, a USB stick or in the network.')}><div className="flex min-w-0 items-center gap-2">{f.path && <span className="max-w-[260px] truncate font-mono text-[12.5px]" title={f.path}>{f.path}</span>}<Button variant="ghost" onClick={async () => { const d = await act(() => invoke('dialog.folder')); if (d) setF((o) => ({ ...o, path: d })) }}><FolderOpen size={14} />{l('Wählen', 'Choose')}</Button></div></Row>}
          {kind === 'webdav' && <>{input('url', l('Adresse', 'Address'), 'https://cloud.beispiel.de/remote.php/dav/files/max/TRM-Craft')}{input('user', l('Benutzer', 'User'), 'max', 'w-56')}<Row title={l('Passwort', 'Password')} hint={l('Bei Nextcloud am besten ein App-Passwort.', 'For Nextcloud use an app password.')}><SecretField name="offsite-access" label={l('Passwort', 'Password')} /></Row></>}
          {kind === 's3' && <>{input('url', l('Endpunkt', 'Endpoint'), 'https://s3.eu-central-1.amazonaws.com')}{input('bucket', 'Bucket', 'trm-backups', 'w-56')}{input('region', 'Region', 'eu-central-1', 'w-56')}{input('user', l('Zugriffsschlüssel', 'Access key'), 'AKIA…', 'w-56')}<Row title={l('Geheimer Schlüssel', 'Secret key')}><SecretField name="offsite-access" label={l('Geheimer Schlüssel', 'Secret key')} /></Row></>}
        </div>
        {needKey && <div className="rounded-tile bg-warn/10 px-4 py-3.5 text-[13px]"><div className="flex items-center gap-2 font-semibold text-warn"><KeyRound size={15} />{l('Hier liegen schon Sicherungen', 'There are backups here already')}</div><p className="mb-3 mt-1 text-dim">{l('Trage den Wiederherstellungs-Schlüssel ein, den du dir damals notiert hast.', 'Enter the recovery key you wrote down back then.')}</p><div className="flex flex-wrap gap-2"><input value={key} onChange={(e) => setKey(e.target.value)} aria-label={l('Wiederherstellungs-Schlüssel', 'Recovery key')} placeholder="XXXXX-XXXXX-XXXXX-XXXXX-XXXXX-XXXXX" className="field w-[340px] max-w-full font-mono" /><Button disabled={busy || key.trim().length < 30} onClick={() => void connect(key.trim())}>{l('Öffnen', 'Open')}</Button></div></div>}
        {!live && !needKey && <Button disabled={!complete || busy} onClick={() => void connect()}>{busy ? l('Wird verbunden …', 'Connecting …') : l('Verbinden', 'Connect')}</Button>}
        {live && <>
          <OffsiteStatus s={st} />
          <div className="flex flex-wrap gap-2"><Button disabled={!!st.job} onClick={() => void act(() => invoke('offsite.run', {}))}>{kind === 'folder' ? <Usb size={14} /> : <Cloud size={14} />}{l('Jetzt sichern', 'Back up now')}</Button>
            <Button variant="ghost" disabled={!!st.job} onClick={() => void act(() => invoke('offsite.check', { full: true }))}><ShieldCheck size={14} />{l('Sicherungen prüfen', 'Verify backups')}</Button>
            <Button variant="ghost" onClick={async () => { const k = await act(() => invoke('offsite.key')); if (k) setShow({ key: k, first: false }) }}><KeyRound size={14} />{l('Schlüssel zeigen', 'Show key')}</Button></div>
          <div className="divide-y divide-line/[0.06]">
            <Row title={l('Zeitplan', 'Schedule')} hint={l('War der PC aus, holt TRM-Craft die Sicherung nach.', 'If the PC was off, TRM-Craft catches up.')}><div className="flex flex-wrap items-center justify-end gap-2"><Segmented id="offsched" label={l('Zeitplan', 'Schedule')} value={saved.schedule} onChange={(schedule) => void update({ offsite: { schedule } })} options={[{ value: 'manual', label: l('Von Hand', 'Manual') }, { value: 'daily', label: l('Täglich', 'Daily') }, { value: 'weekly', label: l('Wöchentlich', 'Weekly') }]} />{saved.schedule !== 'manual' && <input type="time" value={saved.time} aria-label={l('Uhrzeit', 'Time')} onChange={(e) => e.target.value && void update({ offsite: { time: e.target.value } })} className="field w-[124px]" />}</div></Row>
            <Row title={l('Stände je Server', 'Versions per server')} hint={l('Ältere verschwinden von selbst.', 'Older ones are removed automatically.')}><NumberField min={1} max={200} value={saved.keep} onCommit={(keep) => void update({ offsite: { keep } })} label={l('Stände je Server', 'Versions per server')} className="w-24" /></Row>
            {ids.length > 0 && <div className="pb-1 pt-3.5 text-[12.5px] text-muted">{l('Diese Server kommen mit', 'These servers are included')}</div>}
            {ids.map((id) => servers[id] && <Row key={id} title={servers[id].name}><Switch label={`${servers[id].name}: ${l('mitsichern', 'include')}`} checked={!saved.skip.includes(id)} onChange={(v) => void update({ offsite: { skip: v ? saved.skip.filter((x) => x !== id) : [...saved.skip, id] } })} /></Row>)}
          </div>
        </>}
        <Guide title={l('So funktioniert das', 'How this works')}><p>{l('Alles wird auf diesem PC verschlüsselt, bevor es ihn verlässt. Nach dem ersten Mal werden nur Änderungen übertragen. TRM-Craft prüft nach jeder Sicherung, ob alles lesbar ist.', 'Everything is encrypted on this PC before it leaves. After the first time only changes are transferred. TRM-Craft checks after every backup that it can be read.')}</p><p>{l('Neuer PC? Richte dort dasselbe Ziel ein und gib den Schlüssel ein. Danach stehen alle Server unter „Backups“ zur Wiederherstellung bereit.', 'New PC? Set up the same target there and enter the key. All servers can then be restored.')}</p></Guide>
      </>}
      {live && <SnapshotList />}
      {show && <KeyDialog value={show.key} first={show.first} onClose={() => setShow(null)} />}
    </div>
  )
}

/** Alle Stände am zweiten Ziel, für einen Server oder für alle. Auch für Server, die es auf diesem PC nicht mehr gibt. */
export function SnapshotList({ serverId }: { serverId?: string }) {
  const l = useDuo()
  const notify = useStore((x) => x.notify)
  const servers = useStore((x) => x.servers)
  const q = useLoad(() => invoke('offsite.list'), [serverId], l('Stände laden', 'Loading versions'))
  const { reload } = q
  const [all, setAll] = useState(false)
  const [busy, setBusy] = useState(false)
  useEffect(() => onEvent('offsite.done', (r) => { setBusy(false); reload(); if (r.ok && r.result?.serverId) notify(l('Wiederhergestellt.', 'Restored.')); else if (!r.ok && r.error) notify(r.error) }), [reload, notify, l])
  const list = (q.data ?? []).filter((x) => !serverId || x.serverId === serverId)
  const shown = all ? list : list.slice(0, 5)
  const go = async (x: OffsiteSnapshot, mode: 'new' | 'replace') => {
    const msg = mode === 'new' ? l(`„${x.name}“ vom ${dateTime(x.at)} als neuen Server anlegen?`, `Create a new server from “${x.name}”, ${dateTime(x.at)}?`) : l(`„${x.name}“ auf den Stand vom ${dateTime(x.at)} zurücksetzen? Der jetzige Stand wird vorher gesichert.`, `Reset “${x.name}” to ${dateTime(x.at)}? The current state is backed up first.`)
    if (!(await askConfirm(msg, { confirm: l('Wiederherstellen', 'Restore'), danger: mode === 'replace' }))) return
    setBusy(true)
    if (!(await act(async () => { await invoke('offsite.restore', { snapshot: x.id, mode }); return true }))) setBusy(false)
  }
  if (!q.data) return <LoadState q={q} />
  return (
    <section data-snapshots={list.length}>
      <h3 className="mb-1 text-[13px] font-semibold text-dim">{l('Stände am zweiten Ziel', 'Versions at the second target')}</h3>
      {list.length === 0 ? <p className="py-2 text-[13px] text-muted">{l('Noch keine. Die erste Sicherung legt sie an.', 'None yet. The first backup creates them.')}</p> : <ul className="divide-y divide-line/[0.06]">
        {shown.map((x) => <li key={x.id} className="flex flex-wrap items-center gap-x-4 gap-y-2 py-2.5"><div className="min-w-0 flex-1 basis-52"><div className="truncate text-[13.5px] font-medium">{serverId ? dateTime(x.at) : x.name}</div><div className="truncate text-[12.5px] text-muted">{serverId ? '' : `${dateTime(x.at)} · `}{fileSize(x.size)} · {x.mcVersion} · {x.host}</div></div>
          <div className="flex flex-wrap gap-1.5"><Button size="sm" variant="ghost" disabled={busy} onClick={() => void go(x, 'new')}>{l('Als neuer Server', 'As new server')}</Button>
            {servers[x.serverId] && <Button size="sm" variant="ghost" disabled={busy || !['stopped', 'crashed'].includes(servers[x.serverId]!.status)} title={['stopped', 'crashed'].includes(servers[x.serverId]!.status) ? undefined : l('Stoppe den Server zuerst.', 'Stop the server first.')} onClick={() => void go(x, 'replace')}>{l('Zurücksetzen', 'Reset to this')}</Button>}
            <Button size="sm" variant="plain" disabled={busy} onClick={async () => { if (await askConfirm(l(`Stand vom ${dateTime(x.at)} am zweiten Ziel löschen?`, `Delete the version from ${dateTime(x.at)}?`), { confirm: l('Löschen', 'Delete'), danger: true })) void act(() => invoke('offsite.delete', { snapshot: x.id })) }}>{l('Löschen', 'Delete')}</Button></div></li>)}
      </ul>}
      {list.length > 5 && <Button size="sm" variant="plain" onClick={() => setAll((v) => !v)}>{all ? l('Weniger zeigen', 'Show less') : l(`Alle ${list.length} zeigen`, `Show all ${list.length}`)}</Button>}
    </section>
  )
}

/** Kurzfassung im Backup-Reiter eines Servers. */
export function OffsiteCard({ serverId }: { serverId: string }) {
  const l = useDuo()
  const q = useOffsite(l('Backup-Ziel laden', 'Loading backup target'))
  const open = () => { const st = useStore.getState(); st.setSettingsSection('backups'); st.setPage('settings') }
  if (!q.data) return q.status === 'error' ? <LoadState q={q} /> : null
  return (
    <section className="card p-5" data-offsite-card>
      <div className="flex flex-wrap items-start gap-4"><Cloud size={22} strokeWidth={1.5} className="mt-0.5 shrink-0 text-accent" />
        <div className="min-w-0 flex-1 basis-60"><h2 className="text-[14px] font-semibold">{l('Zweites Backup-Ziel', 'Second backup target')}</h2>{q.data.ready ? <div className="mt-1"><OffsiteStatus s={q.data} /></div> : <p className="mt-0.5 text-[12.5px] leading-snug text-muted">{l('Sichere deine Server zusätzlich verschlüsselt auf einem USB-Stick, im Netzwerk oder online.', 'Also back up your servers, encrypted, to a USB stick, the network or online.')}</p>}</div>
        <div className="flex gap-2">{q.data.ready && <Button disabled={!!q.data.job} onClick={() => void act(() => invoke('offsite.run', { serverId }))}>{l('Jetzt sichern', 'Back up now')}</Button>}<Button variant="ghost" onClick={open}>{q.data.ready ? l('Einstellungen', 'Settings') : l('Einrichten', 'Set up')}</Button></div></div>
      {q.data.ready && <div className="mt-4 border-t border-line/[0.06] pt-4"><SnapshotList serverId={serverId} /></div>}
    </section>
  )
}
