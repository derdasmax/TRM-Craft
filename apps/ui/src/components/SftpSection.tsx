import { Check, Copy, Dices, ExternalLink, Eye, EyeOff, KeyRound, Plug, ShieldAlert, Trash2, Unplug, UserPlus } from 'lucide-react'
import { useEffect, useMemo, useState } from 'react'
import clsx from 'clsx'
import type { SftpAddress, SftpAuditView, SftpGrantView, SftpStatus, SftpUserView } from '@trm/core'
import { Button, Row, Section, Segmented, Switch } from './ui'
import { act } from '../lib/act'
import { invoke } from '../lib/bridge'
import { useStore } from '../lib/store'

const field = 'no-drag hairline h-9 select-text rounded-ctl bg-raised/60 px-3 text-[13px] outline-none focus:border-accent/50'
const KIND_TEXT: Record<SftpAuditView['kind'], string> = {
  login: 'Angemeldet', 'login-failed': 'Anmeldung fehlgeschlagen', locked: 'Gesperrt (zu viele Fehlversuche)', logout: 'Abgemeldet', upload: 'Hochgeladen', download: 'Heruntergeladen',
  delete: 'Gelöscht', rename: 'Umbenannt', mkdir: 'Ordner angelegt', rmdir: 'Ordner gelöscht', setstat: 'Geändert', denied: 'Abgelehnt',
}

function copy(text: string, what = 'Kopiert.') {
  void navigator.clipboard.writeText(text).then(() => useStore.getState().notify(what), () => useStore.getState().notify('Kopieren nicht möglich.'))
}

/** Adresse so zeigen, wie man sie in WinSCP/FileZilla einträgt. Hinter einem Tunnel sieht der Server nur „127.0.0.1“. */
const ipLabel = (ip: string) => (ip === '127.0.0.1' || ip === '::1' || ip.startsWith('::ffff:127.') ? `${ip} (lokal oder Tunnel)` : ip)

function Pill({ ok, children }: { ok: boolean; children: React.ReactNode }) {
  return <span className={clsx('rounded-full px-2.5 py-0.5 text-[11.5px]', ok ? 'border border-[#23402F] bg-[#121C16] text-accent' : 'bg-raised text-muted')}>{children}</span>
}

function UserForm({ existing, onDone }: { existing?: SftpUserView; onDone: () => void }) {
  const servers = Object.values(useStore((s) => s.servers)).sort((a, b) => a.createdAt.localeCompare(b.createdAt))
  const notify = useStore((s) => s.notify)
  const [name, setName] = useState(existing?.name ?? '')
  const [password, setPassword] = useState('')
  const [show, setShow] = useState(false)
  const [key, setKey] = useState('')
  const [grants, setGrants] = useState<Record<string, 'none' | 'ro' | 'rw'>>(() => Object.fromEntries(servers.map((s) => { const g = existing?.grants.find((x) => x.serverId === s.id); return [s.id, g ? (g.write ? 'rw' : 'ro') : 'none'] })))
  const [busy, setBusy] = useState(false)
  const toGrants = (): SftpGrantView[] => Object.entries(grants).filter(([, v]) => v !== 'none').map(([serverId, v]) => ({ serverId, write: v === 'rw' }))
  const generate = async () => { const p = await act(() => invoke('sftp.generatePassword')); if (p) { setPassword(p); setShow(true) } }
  const save = async () => {
    setBusy(true)
    const ok = await act(async () => {
      if (existing) await invoke('sftp.users.update', { name: existing.name, grants: toGrants(), ...(password ? { password } : {}), ...(key.trim() ? { addPublicKey: key.trim() } : {}) })
      else await invoke('sftp.users.create', { name, grants: toGrants(), ...(password ? { password } : {}), ...(key.trim() ? { publicKey: key.trim() } : {}) })
      return true
    })
    setBusy(false)
    if (ok) { notify(existing ? 'Benutzer gespeichert.' : password ? 'Benutzer angelegt. Notiere dir das Passwort jetzt: Es wird nicht noch einmal angezeigt.' : 'Benutzer angelegt.'); onDone() }
  }
  return (
    <div className="glass my-3 space-y-3 rounded-card p-4" data-sftp="user-form">
      <div className="grid gap-3 sm:grid-cols-2">
        <label className="block"><span className="mb-1.5 block text-[12.5px] text-muted">Benutzername</span>
          <input value={name} disabled={!!existing} onChange={(e) => setName(e.target.value.toLowerCase())} maxLength={32} placeholder="z. B. freund1" className={clsx(field, 'w-full disabled:opacity-60')} aria-label="Benutzername" /></label>
        <label className="block"><span className="mb-1.5 block text-[12.5px] text-muted">Passwort {existing ? '(leer = unverändert)' : '(mindestens 12 Zeichen)'}</span>
          <div className="flex gap-2">
            <input value={password} type={show ? 'text' : 'password'} onChange={(e) => setPassword(e.target.value)} maxLength={128} autoComplete="new-password" className={clsx(field, 'min-w-0 flex-1 font-mono')} aria-label="Passwort" />
            <button type="button" aria-label={show ? 'Passwort verbergen' : 'Passwort zeigen'} onClick={() => setShow((v) => !v)} className="no-drag hairline grid h-9 w-9 place-items-center rounded-ctl bg-raised/60 text-muted hover:text-fg">{show ? <EyeOff size={15} /> : <Eye size={15} />}</button>
            <Button variant="ghost" type="button" onClick={() => void generate()}><Dices size={14} />Erzeugen</Button>
          </div></label>
      </div>
      <label className="block"><span className="mb-1.5 block text-[12.5px] text-muted">Öffentlicher SSH-Schlüssel (optional, nur die .pub-Zeile „ssh-ed25519 AAAA…“)</span>
        <textarea value={key} onChange={(e) => setKey(e.target.value)} rows={2} spellCheck={false} className={clsx(field, 'h-auto w-full resize-none py-2 font-mono text-[12px]')} aria-label="Öffentlicher SSH-Schlüssel" /></label>
      <div>
        <div className="mb-1.5 text-[12.5px] text-muted">Zugriff auf Server</div>
        {servers.length === 0 ? <p className="text-[12.5px] text-muted">Es gibt noch keinen Server.</p> : (
          <ul className="space-y-1.5">
            {servers.map((s) => (
              <li key={s.id} className="flex items-center justify-between gap-3 text-[13px]">
                <span className="truncate">{s.name}</span>
                <select value={grants[s.id] ?? 'none'} onChange={(e) => setGrants((g) => ({ ...g, [s.id]: e.target.value as 'none' | 'ro' | 'rw' }))} className={clsx(field, 'w-52')} aria-label={`Zugriff auf ${s.name}`}>
                  <option value="none">Kein Zugriff</option><option value="ro">Nur lesen</option><option value="rw">Lesen und Schreiben</option>
                </select>
              </li>
            ))}
          </ul>
        )}
      </div>
      <div className="flex justify-end gap-2"><Button variant="ghost" onClick={onDone}>Abbrechen</Button><Button disabled={busy || (!existing && !name.trim())} onClick={() => void save()}>{existing ? 'Speichern' : 'Benutzer anlegen'}</Button></div>
    </div>
  )
}

function UserRow({ u, onEdit }: { u: SftpUserView; onEdit: () => void }) {
  const servers = useStore((s) => s.servers)
  const notify = useStore((s) => s.notify)
  return (
    <li className="flex flex-wrap items-center gap-3 py-3">
      <div className="min-w-0 flex-1">
        <div className="flex items-center gap-2 text-[13.5px] font-medium">{u.name}{!u.enabled && <Pill ok={false}>deaktiviert</Pill>}{u.hasPassword && <Pill ok>Passwort</Pill>}{u.keyCount > 0 && <Pill ok><KeyRound size={11} className="mr-1 inline" />{u.keyCount} Schlüssel</Pill>}</div>
        <div className="mt-0.5 text-[12px] text-muted">{u.grants.length === 0 ? 'Kein Server freigegeben' : u.grants.map((g) => `${servers[g.serverId]?.name ?? 'gelöschter Server'} (${g.write ? 'lesen+schreiben' : 'nur lesen'})`).join(' · ')}</div>
      </div>
      <Button variant="ghost" onClick={onEdit}>Bearbeiten</Button>
      <Button variant="ghost" onClick={() => void act(() => invoke('sftp.users.update', { name: u.name, enabled: !u.enabled }))}>{u.enabled ? 'Sperren' : 'Aktivieren'}</Button>
      <button aria-label={`Benutzer ${u.name} löschen`} title="Löschen" onClick={async () => { if (!window.confirm(`Benutzer „${u.name}“ löschen? Laufende Verbindungen werden getrennt.`)) return; if ((await act(async () => { await invoke('sftp.users.remove', u.name); return true })) ) notify('Benutzer gelöscht.') }} className="no-drag grid h-8 w-8 place-items-center rounded-ctl text-muted hover:bg-danger/10 hover:text-danger"><Trash2 size={15} /></button>
    </li>
  )
}

function ConnectionCard({ st }: { st: SftpStatus }) {
  const [user, setUser] = useState('')
  const address: SftpAddress | undefined = st.addresses.find((a) => a.kind === st.access) ?? (st.access === 'local' ? st.addresses[0] : undefined)
  const u = user || st.users[0]?.name || 'benutzername'
  const url = address ? `sftp://${u}@${address.host}:${address.port}/` : ''
  return (
    <div className="glass rounded-card p-4" data-sftp="connection">
      <div className="mb-2 flex items-center gap-2 font-display text-[15px] font-semibold"><Plug size={16} className="text-accent" />Verbindung</div>
      {!address ? (
        <p className="text-[13px] text-muted">{st.access === 'tailscale' ? 'Tailscale ist nicht verbunden. Siehe die Tailscale-Karte unten.' : 'Für diese Zugangsart gibt es noch keine Adresse.'}</p>
      ) : (
        <>
          <dl className="grid grid-cols-[auto_1fr] gap-x-4 gap-y-1.5 text-[13px]">
            <dt className="text-muted">Protokoll</dt><dd>SFTP (SSH-Dateiübertragung)</dd>
            <dt className="text-muted">Adresse</dt><dd className="select-text font-mono">{address.host}</dd>
            <dt className="text-muted">Port</dt><dd className="select-text font-mono">{address.port}</dd>
            <dt className="text-muted">Benutzer</dt>
            <dd>{st.users.length > 1 ? <select value={u} onChange={(e) => setUser(e.target.value)} className={clsx(field, 'h-8 w-48')} aria-label="Benutzer für die Verbindungsdaten">{st.users.map((x) => <option key={x.name}>{x.name}</option>)}</select> : <span className="select-text font-mono">{u}</span>}</dd>
          </dl>
          {address.note && <p className="mt-2 text-[12px] text-muted">{address.note}</p>}
          <div className="mt-3 flex flex-wrap gap-2">
            <Button variant="ghost" onClick={() => copy(`${address.host}:${address.port}`, 'Adresse mit Port kopiert.')}><Copy size={14} />Adresse kopieren</Button>
            <Button variant="ghost" onClick={() => copy(url, 'sftp://-Link kopiert. WinSCP und FileZilla verstehen ihn.')}><Copy size={14} />sftp://-Link</Button>
            <Button onClick={async () => { const ok = await act(() => invoke('sftp.openInConnect', { host: address.host, port: address.port, user: u })); if (ok === false) useStore.getState().notify('TRM-Connect ist nicht installiert oder nicht mit dem Link „trm-connect://“ verknüpft.') }}><ExternalLink size={14} />In TRM-Connect öffnen</Button>
          </div>
        </>
      )}
    </div>
  )
}

function TailscaleCard({ st }: { st: SftpStatus }) {
  const t = st.tailscale
  const [busy, setBusy] = useState(false)
  return (
    <div className="glass rounded-card p-4" data-sftp="tailscale">
      <div className="mb-2 flex items-center justify-between gap-2"><div className="font-display text-[15px] font-semibold">Tailscale (kostenlos, ohne Router-Einstellung)</div><Pill ok={t.running}>{t.running ? 'verbunden' : t.installed ? 'nicht verbunden' : 'nicht installiert'}</Pill></div>
      {t.running ? (
        <p className="text-[13px]">Deine Tailscale-Adresse: <span className="select-text font-mono">{t.dnsName ?? t.ips[0]}</span>{t.ips[0] && t.dnsName ? <span className="text-muted"> ({t.ips[0]})</span> : null}</p>
      ) : (
        <p className="text-[13px] text-muted">{t.error ?? 'Tailscale macht aus deinen Geräten ein privates Netzwerk. So erreichst du den SFTP-Server von unterwegs, ohne dass du am Router etwas freigeben musst.'}</p>
      )}
      <ol className="mt-3 list-decimal space-y-1 pl-5 text-[12.5px] text-muted">
        <li>Tailscale auf diesem PC installieren und anmelden.</li>
        <li>Tailscale auf dem Handy oder Laptop installieren und mit demselben Konto anmelden.</li>
        <li>Dort die Adresse oben in WinSCP, FileZilla oder TRM-Connect eintragen.</li>
      </ol>
      <div className="mt-3 flex flex-wrap gap-2">
        {!t.installed && <Button variant="ghost" onClick={() => void invoke('shell.openExternal', 'https://tailscale.com/download')}><ExternalLink size={14} />Tailscale herunterladen</Button>}
        <Button variant="ghost" disabled={busy} onClick={async () => { setBusy(true); await act(() => invoke('sftp.tailscale')); await act(() => invoke('sftp.status').then((s) => useStore.setState({ sftp: s }))); setBusy(false) }}>Erneut prüfen</Button>
      </div>
    </div>
  )
}

function Connections({ st }: { st: SftpStatus }) {
  if (st.connections.length === 0) return <p className="py-3 text-[13px] text-muted">Gerade ist niemand verbunden.</p>
  return (
    <ul className="divide-y divide-line/[0.08]">
      {st.connections.map((c) => (
        <li key={c.id} className="flex items-center gap-3 py-2.5 text-[13px]">
          <div className="min-w-0 flex-1"><span className="font-medium">{c.user}</span> <span className="font-mono text-[12px] text-muted">{ipLabel(c.ip)}</span><div className="text-[12px] text-muted">seit {new Date(c.since).toLocaleTimeString()}</div></div>
          <Button variant="ghost" onClick={() => void act(() => invoke('sftp.disconnect', c.id))}><Unplug size={14} />Trennen</Button>
        </li>
      ))}
    </ul>
  )
}

function AuditList({ rows }: { rows: SftpAuditView[] }) {
  if (rows.length === 0) return <p className="py-3 text-[13px] text-muted">Noch keine Einträge.</p>
  return (
    <ul className="max-h-80 divide-y divide-line/[0.06] overflow-y-auto text-[12.5px]">
      {rows.map((r, i) => (
        <li key={`${r.ts}${i}`} className="flex flex-wrap gap-x-3 py-1.5">
          <span className="font-mono text-muted">{new Date(r.ts).toLocaleString()}</span>
          <span className={clsx(r.kind === 'login-failed' || r.kind === 'locked' || r.kind === 'denied' ? 'text-warn' : '')}>{KIND_TEXT[r.kind]}</span>
          <span className="font-medium">{r.user || '–'}</span>
          <span className="font-mono text-muted">{ipLabel(r.ip)}</span>
          {r.path && <span className="select-text truncate font-mono">{r.path}</span>}
          {r.bytes ? <span className="text-muted">{(r.bytes / 1024).toFixed(1)} KB</span> : null}
          {r.detail && <span className="text-muted">{r.detail}</span>}
        </li>
      ))}
    </ul>
  )
}

/** Bereich „SFTP-Zugang“ in den Einstellungen. */
export function SftpSection() {
  const st = useStore((s) => s.sftp)
  const notify = useStore((s) => s.notify)
  const [editing, setEditing] = useState<string | 'new' | null>(null)
  const [port, setPort] = useState(2022)
  const [audit, setAudit] = useState<SftpAuditView[] | null>(null)
  const [busy, setBusy] = useState(false)
  useEffect(() => { if (st) setPort(st.port) }, [st?.port]) // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => { void invoke('sftp.status').then((s) => useStore.setState({ sftp: s })).catch(() => {}) }, [])
  const editUser = useMemo(() => st?.users.find((u) => u.name === editing), [st, editing])
  if (!st) return <Section title="SFTP-Zugang"><div className="py-4 text-[13px] text-muted">Wird geladen …</div></Section>
  const toggle = async (on: boolean) => { setBusy(true); const r = await act(() => invoke('sftp.setEnabled', on)); setBusy(false); if (r) useStore.setState({ sftp: r }) }
  const exposed = st.running && st.access !== 'local'
  return (
    <Section title="SFTP-Zugang">
      <div className="py-3" data-sftp="section">
        <div className="mb-3 flex gap-3 rounded-card bg-warn/10 p-3 text-[12.5px]" role="note">
          <ShieldAlert size={18} className="mt-0.5 shrink-0 text-warn" strokeWidth={1.75} />
          <p>{exposed ? 'Achtung: Der SFTP-Zugang ist über das Internet erreichbar. Nur Personen mit Benutzername und Passwort (oder Schlüssel) kommen hinein. Nutze starke Passwörter und lege nur Benutzer an, denen du vertraust.' : 'SFTP ist verschlüsselt (kein unverschlüsseltes FTP). Standardmäßig ist es aus und nur im Heimnetz erreichbar. Von außen wird es erst über Tailscale oder einen Tunnel erreichbar.'}</p>
        </div>
      </div>
      <Row title="SFTP-Server" hint={st.running ? `Läuft auf Port ${st.port}, solange die App läuft (auch im Tray).` : 'Ausgeschaltet. Es lauscht nichts.'}>
        <div className="flex items-center gap-3"><Pill ok={st.running}>{st.running ? 'läuft' : 'aus'}</Pill><Switch label="SFTP-Server" checked={st.enabled} onChange={(v) => void toggle(v)} /></div>
      </Row>
      {st.error && <div className="py-3 text-[13px] text-danger" role="alert" data-state="error">{st.error}</div>}
      <Row title="Port" hint="Standard ist 2022. Ist er belegt, wähle einen anderen.">
        <div className="flex items-center gap-2">
          <input type="number" min={1024} max={65535} value={port} onChange={(e) => setPort(Number(e.target.value))} className={clsx(field, 'w-28 font-mono tabular-nums')} aria-label="SFTP-Port" />
          <Button variant="ghost" disabled={busy || port === st.port} onClick={async () => { setBusy(true); const r = await act(() => invoke('sftp.setPort', port)); setBusy(false); if (r) { useStore.setState({ sftp: r }); notify(r.error ?? 'Port gespeichert.') } }}>Übernehmen</Button>
        </div>
      </Row>
      <Row title="Host-Schlüssel" hint="Beim ersten Verbinden zeigen WinSCP und FileZilla diesen Fingerabdruck. Vergleiche ihn, bevor du bestätigst.">
        {st.fingerprint ? <div className="flex items-center gap-2"><span className="max-w-[320px] select-text break-all font-mono text-[11.5px]">{st.fingerprint}</span><button aria-label="Fingerabdruck kopieren" onClick={() => copy(st.fingerprint!, 'Fingerabdruck kopiert.')} className="no-drag grid h-8 w-8 place-items-center rounded-ctl text-muted hover:text-fg"><Copy size={14} /></button></div> : <span className="text-[12.5px] text-muted">Wird beim ersten Einschalten erzeugt.</span>}
      </Row>
      <Row title="Zugangsart" hint="Wie du von außen verbindest. Eine Portfreigabe am Router ist nicht nötig.">
        <Segmented id="sftp-access" value={st.access} onChange={(a) => void act(() => invoke('sftp.setAccess', a).then((r) => useStore.setState({ sftp: r })))} options={[{ value: 'local', label: 'Nur Heimnetz' }, { value: 'tailscale', label: 'Tailscale' }, { value: 'playit', label: 'playit.gg' }]} />
      </Row>
      {st.access === 'playit' && <div className="py-3 text-[12.5px] text-muted">Der Zugang über playit.gg folgt im nächsten Update. Bis dahin: Tailscale (kostenlos) oder Heimnetz.</div>}
      <div className="grid gap-4 py-4 lg:grid-cols-2">
        <ConnectionCard st={st} />
        <TailscaleCard st={st} />
      </div>
      <div className="py-3">
        <div className="mb-1 flex items-center justify-between"><h3 className="font-display text-[15px] font-semibold">Benutzer</h3>{editing === null && <Button onClick={() => setEditing('new')}><UserPlus size={14} />Benutzer anlegen</Button>}</div>
        {editing === 'new' && <UserForm onDone={() => setEditing(null)} />}
        {editUser && <UserForm key={editUser.name} existing={editUser} onDone={() => setEditing(null)} />}
        {st.users.length === 0 ? <p className="py-3 text-[13px] text-muted">Noch kein Benutzer. Ohne Benutzer kann sich niemand verbinden.</p> : <ul className="divide-y divide-line/[0.08]">{st.users.map((u) => <UserRow key={u.name} u={u} onEdit={() => setEditing(u.name)} />)}</ul>}
      </div>
      <div className="py-3"><h3 className="mb-1 font-display text-[15px] font-semibold">Aktive Verbindungen</h3><Connections st={st} /></div>
      <div className="py-3" data-sftp="audit">
        <div className="mb-1 flex items-center justify-between"><h3 className="font-display text-[15px] font-semibold">Verlauf</h3><Button variant="ghost" onClick={async () => setAudit((await act(() => invoke('sftp.audit'))) ?? [])}>{audit ? 'Aktualisieren' : 'Anzeigen'}</Button></div>
        {audit && <AuditList rows={audit} />}
        <p className="mt-2 flex items-center gap-1.5 text-[12px] text-muted"><Check size={12} />Anmeldungen und Dateiänderungen (wer, was, wann, IP) stehen auch in der Datei logs\sftp-audit.log.</p>
      </div>
    </Section>
  )
}

/** Kleine Karte pro Server (Reiter „Dateien“): wer per SFTP auf diesen Server darf und wie man verbindet. */
export function SftpServerCard({ serverId }: { serverId: string }) {
  const st = useStore((s) => s.sftp)
  const setPage = useStore((s) => s.setPage)
  if (!st) return null
  const users = st.users.filter((u) => u.enabled && u.grants.some((g) => g.serverId === serverId))
  const address = st.addresses.find((a) => a.kind === st.access) ?? (st.access === 'local' ? st.addresses[0] : undefined)
  return (
    <div className="glass mb-4 flex flex-wrap items-center gap-x-4 gap-y-2 rounded-card px-4 py-3 text-[13px]" data-sftp="server-card">
      <Plug size={16} className="shrink-0 text-accent" />
      <span className="font-medium">SFTP-Zugang</span>
      {!st.enabled ? <span className="text-muted">ist ausgeschaltet.</span> : !st.running ? <span className="text-danger">{st.error ?? 'läuft nicht.'}</span> : (
        <>
          <Pill ok>läuft</Pill>
          {address ? <span className="select-text font-mono text-[12.5px]">{address.host}:{address.port}</span> : <span className="text-muted">noch keine Adresse für „{st.access}“</span>}
          <span className="text-muted">{users.length === 0 ? 'Kein Benutzer hat Zugriff auf diesen Server.' : users.map((u) => `${u.name} (${u.grants.find((g) => g.serverId === serverId)?.write ? 'schreiben' : 'lesen'})`).join(', ')}</span>
          {address && <button aria-label="Adresse kopieren" onClick={() => copy(`${address.host}:${address.port}`, 'Adresse kopiert.')} className="no-drag grid h-7 w-7 place-items-center rounded-ctl text-muted hover:text-fg"><Copy size={13} /></button>}
        </>
      )}
      <button className="no-drag ml-auto text-accent hover:underline" onClick={() => setPage('settings')}>SFTP-Einstellungen</button>
    </div>
  )
}
