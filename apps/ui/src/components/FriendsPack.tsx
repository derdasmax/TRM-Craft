import { Check, Copy, Download, Gift, QrCode as QrIcon, RefreshCw } from 'lucide-react'
import { useCallback, useEffect, useRef, useState } from 'react'
import { LOADER_INFO, type AppEvents, type FriendsState, type ServerView } from '@trm/core'
import { act } from '../lib/act'
import { askConfirm } from '../lib/ask'
import { invoke, onEvent } from '../lib/bridge'
import { copyText } from '../lib/clipboard'
import { useDuo } from '../lib/duo'
import { dateTime, fileSize } from '../lib/format'
import { useLoad } from '../lib/load'
import { useStore } from '../lib/store'
import { LoadState } from './LoadState'
import { QrCode } from './QrCode'
import { Button, Dialog, Switch } from './ui'

/** Modpack für Freunde: ein Klick, dann ein Link. */
export function FriendsPack({ server }: { server: ServerView }) {
  const l = useDuo()
  const notify = useStore((s) => s.notify)
  const [open, setOpen] = useState(false)
  const [busy, setBusy] = useState(false)
  const [fresh, setFresh] = useState<FriendsState | null>(null)
  const q = useLoad(() => invoke('friends.get', server.id), [server.id], l('Modpack laden', 'Loading modpack'))
  const { reload } = q
  const news = useCallback((p: AppEvents['servers.pack']) => { if (p.id === server.id) { setFresh(null); reload() } }, [server.id, reload])
  useEffect(() => onEvent('servers.pack', news), [news])
  const st = fresh ?? q.data
  if (q.status === 'error' && !st) return <LoadState q={q} />
  if (!st?.supported) return null
  const pack = st.pack
  const run = async (fn: () => Promise<FriendsState>) => { setBusy(true); const r = await act(fn); setBusy(false); if (r) setFresh(r); return r }
  const build = async () => { const r = await run(() => invoke('friends.build', server.id)); if (r?.pack) setOpen(true) }
  const last = pack?.changes[0]
  return (
    <div className="card px-5 py-4" data-friends={pack?.version ?? 0}>
      <h2 className="flex items-center gap-2 text-[14px] font-semibold"><Gift size={16} strokeWidth={1.8} className="text-accent" />{l('Modpack für Freunde', 'Modpack for friends')}</h2>
      {!pack ? <p className="mt-1 text-[12.5px] leading-snug text-muted">{l('Alle Mods, die deine Freunde brauchen, in einem Paket. Mit Link statt langer Anleitung.', 'All mods your friends need in one package. A link instead of a long guide.')}</p>
        : <p className="mt-1 text-[12.5px] leading-snug text-muted" role="status">{last && last.version > 1 && Date.now() - last.at < 7 * 86_400_000 ? <span className="font-semibold text-accent">{l('Modpack aktualisiert', 'Modpack updated')} · </span> : null}Version {pack.version} · {pack.mods.filter((m) => m.included).length} Mods{st.outdated ? ` · ${l('neue Version entsteht gleich', 'new version coming up')}` : ''}</p>}
      {pack?.error && <p className="mt-2 text-[12.5px] text-danger">{pack.error}</p>}
      <Button className="mt-3.5 w-full" variant={pack ? 'ghost' : 'primary'} disabled={busy} onClick={() => (pack ? setOpen(true) : void build())}>{busy ? l('Wird gebaut …', 'Building …') : pack ? l('Teilen und ansehen', 'Share and view') : l('Modpack erstellen', 'Create modpack')}</Button>
      {open && pack && <PackDialog server={server} st={st} busy={busy} run={run} notify={notify} onClose={() => setOpen(false)} />}
    </div>
  )
}

function PackDialog({ server, st, busy, run, notify, onClose }: { server: ServerView; st: FriendsState; busy: boolean; run: (fn: () => Promise<FriendsState>) => Promise<FriendsState | undefined>; notify: (t: string) => void; onClose: () => void }) {
  const l = useDuo()
  const share = useStore((s) => s.settings.share)
  const update = useStore((s) => s.update)
  const pack = st.pack!
  const [qr, setQr] = useState<string | null>(null)
  const [copied, setCopied] = useState('')
  const timer = useRef<ReturnType<typeof setTimeout>>()
  useEffect(() => () => clearTimeout(timer.current), [])
  const copy = (u: string) => { copyText(u).then(() => { setCopied(u); clearTimeout(timer.current); timer.current = setTimeout(() => setCopied(''), 1800) }, () => notify(l('Kopieren ging nicht.', 'Could not copy.'))) }
  const on = async (v: boolean) => {
    // Im Heimnetz verteilt ein kleiner eigener Dienst das Paket. Er läuft nur, solange etwas freigegeben ist.
    if (v && !share.enabled) await act(async () => { await update({ share: { enabled: true } }); return true })
    await run(() => invoke('friends.share', { id: server.id, on: v }))
  }
  const why = { client: l('wird im Spiel gebraucht', 'needed in the game'), server: l('nur für den Server', 'server only'), manual: l('von dir gewählt', 'chosen by you') }
  return (
    <Dialog label={l('Modpack für Freunde', 'Modpack for friends')} onClose={onClose} width={620}>
      <div className="min-h-0 flex-1 space-y-5 overflow-y-auto p-7" data-friends-dialog>
        <div className="pr-10"><h2 className="text-[21px] font-bold tracking-[-0.02em]">{l('Modpack für Freunde', 'Modpack for friends')}</h2><p className="mt-1 text-[13px] text-muted">Version {pack.version} · {LOADER_INFO[pack.loader].label} {pack.loaderVersion} · {fileSize(pack.size)} · {dateTime(pack.built)}</p></div>
        <div className="rounded-tile bg-line/[0.05] px-4 py-3">
          <div className="flex items-center justify-between gap-4"><div className="min-w-0"><div className="text-[13.5px] font-medium">{l('Mit Link teilen', 'Share by link')}</div><div className="text-[12.5px] text-muted">{l('Freunde öffnen den Link und klicken auf „In Prism Launcher öffnen“. Neue Versionen kommen unter demselben Link.', 'Friends open the link and click “Open in Prism Launcher”. New versions use the same link.')}</div></div><Switch label={l('Link teilen', 'Share link')} checked={pack.shared} disabled={busy} onChange={(v) => void on(v)} /></div>
          {pack.shared && st.links.map((x) => <div key={x.url} className="mt-3 border-t border-line/[0.06] pt-3"><div className="text-[12px] text-muted">{x.kind === 'tunnel' ? l('Von überall', 'From anywhere') : l('Im Heimnetz', 'At home')}</div>
            <div className="mt-1 flex flex-wrap items-center gap-2"><span className="min-w-0 flex-1 basis-60 select-text break-all font-mono text-[12.5px]">{x.url}</span><Button size="sm" onClick={() => copy(x.url)}>{copied === x.url ? <Check size={13} /> : <Copy size={13} />}{copied === x.url ? l('Kopiert', 'Copied') : l('Kopieren', 'Copy')}</Button><Button size="sm" variant="ghost" aria-expanded={qr === x.url} onClick={() => setQr((q) => (q === x.url ? null : x.url))}><QrIcon size={13} />{l('QR-Code', 'QR code')}</Button></div>
            {qr === x.url && <div className="mt-3 grid place-items-center"><QrCode text={x.url} size={180} /></div>}</div>)}
          {pack.shared && st.shareError && <p className="mt-3 text-[12.5px] text-danger">{st.shareError}</p>}
          {pack.shared && !st.links.some((x) => x.kind === 'tunnel') && <p className="mt-3 text-[12.5px] text-muted">{l('Für Freunde außerhalb deines Heimnetzes: Richte unter „Netzwerk & Fernzugriff“ den Tunnel ein oder schicke ihnen die Datei.', 'For friends outside your home network: set up the tunnel under “Network & remote access” or send them the file.')}</p>}
        </div>
        <div className="flex flex-wrap gap-2">
          <Button variant="ghost" onClick={async () => { const dest = await act(() => invoke('dialog.save', { defaultName: pack.file })); if (dest && (await run(() => invoke('friends.export', { id: server.id, dest: dest.endsWith('.mrpack') ? dest : `${dest}.mrpack` })))) notify(l('Gespeichert. Prism Launcher und die Modrinth App öffnen die Datei direkt.', 'Saved. Prism Launcher and the Modrinth App open the file directly.')) }}><Download size={14} />{l('Als Datei speichern', 'Save as file')}</Button>
          <Button variant="ghost" disabled={busy} onClick={() => void run(() => invoke('friends.build', server.id))}><RefreshCw size={14} />{busy ? l('Wird gebaut …', 'Building …') : l('Neu bauen', 'Rebuild')}</Button>
          {pack.shared && <Button variant="plain" disabled={busy} onClick={async () => { if (await askConfirm(l('Neuen Link erzeugen? Der alte funktioniert danach nicht mehr.', 'Create a new link? The old one stops working.'), { confirm: l('Neuer Link', 'New link'), danger: true })) void run(() => invoke('friends.newLink', server.id)) }}>{l('Neuer Link', 'New link')}</Button>}
        </div>
        <section><h3 className="mb-1 text-[13px] font-semibold text-dim">Mods</h3>
          {pack.mods.length === 0 ? <p className="py-2 text-[13px] text-muted">{l('Der Server hat keine Mods. Das Paket enthält nur Minecraft und den Loader.', 'The server has no mods. The package only contains Minecraft and the loader.')}</p> : <ul className="divide-y divide-line/[0.06]">{pack.mods.map((m) => <li key={m.file} className="flex items-center justify-between gap-4 py-2"><div className="min-w-0"><div className="truncate text-[13.5px] font-medium">{m.title}</div><div className="truncate text-[12px] text-muted">{m.version ?? m.file} · {why[m.why]}{m.from === 'file' ? ` · ${l('liegt im Paket', 'inside the package')}` : ''}</div></div><Switch label={`${m.title}: ${l('mitgeben', 'include')}`} checked={m.included} disabled={busy} onChange={(include) => void run(() => invoke('friends.choose', { id: server.id, file: m.file, include }))} /></li>)}</ul>}</section>
        {pack.changes.length > 0 && <section><h3 className="mb-1 text-[13px] font-semibold text-dim">{l('Verlauf', 'History')}</h3><ul className="space-y-2 text-[12.5px]">{pack.changes.slice(0, 6).map((c) => <li key={c.version}><b>Version {c.version}</b> <span className="text-muted">· {dateTime(c.at)}</span>{[[l('Neu', 'New'), c.added], [l('Aktualisiert', 'Updated'), c.updated], [l('Entfernt', 'Removed'), c.removed]].filter(([, v]) => v!.length).map(([k, v]) => <div key={String(k)} className="text-dim">{k}: {(v as string[]).join(', ')}</div>)}</li>)}</ul></section>}
      </div>
    </Dialog>
  )
}
