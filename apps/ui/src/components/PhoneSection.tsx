import { Copy, RefreshCw, Send } from 'lucide-react'
import { useCallback, useEffect, useState } from 'react'
import type { AppEvents, PhoneEvent, PhoneState } from '@trm/core'
import { act } from '../lib/act'
import { askConfirm } from '../lib/ask'
import { invoke, onEvent } from '../lib/bridge'
import { copyText } from '../lib/clipboard'
import { useDuo } from '../lib/duo'
import { useLoad } from '../lib/load'
import { useStore } from '../lib/store'
import { Guide } from './Guide'
import { LoadState } from './LoadState'
import { QrCode } from './QrCode'
import { Button, Row, Switch } from './ui'

const EVENTS: PhoneEvent[] = ['crash', 'join', 'problem', 'update', 'backup']

/** Nachrichten aufs Handy: über ntfy oder als Direktnachricht vom Discord-Bot. */
export function PhoneSection() {
  const l = useDuo()
  const s = useStore((x) => x.settings.phone)
  const update = useStore((x) => x.update)
  const notify = useStore((x) => x.notify)
  const [fresh, setFresh] = useState<PhoneState | null>(null)
  const [server, setServer] = useState(s.server)
  const [busy, setBusy] = useState(false)
  const q = useLoad(() => invoke('phone.state'), [s.server], l('Handy-Meldungen laden', 'Loading phone notifications'))
  const { reload } = q
  const again = useCallback((p: AppEvents['discord.state']) => { if (p.phase === 'online') { setFresh(null); reload() } }, [reload])
  useEffect(() => onEvent('discord.state', again), [again])
  const st = fresh ?? q.data
  if (!st) return <LoadState q={q} />
  const topic = async () => { const r = await act(() => invoke('phone.newTopic')); if (r) setFresh(r); return !!r }
  const names: Record<PhoneEvent, [string, string]> = {
    crash: [l('Server abgestürzt', 'Server crashed'), l('Kommt immer an, auch nachts.', 'Always arrives, even at night.')], join: [l('Freunde kommen online', 'Friends come online'), l('Wenn jemand auf einen deiner Server kommt.', 'When someone joins one of your servers.')],
    problem: [l('Problem gefunden', 'Problem found'), l('Wenn der Assistent etwas entdeckt.', 'When the assistant finds something.')], update: [l('Updates', 'Updates'), l('Wenn TRM-Craft sich aktualisiert hat.', 'When TRM-Craft has updated itself.')], backup: [l('Backup fehlgeschlagen', 'Backup failed'), l('Wenn eine Sicherung fehlschlägt.', 'When a backup fails.')],
  }
  const on = s.ntfy || s.discord
  const saveServer = () => { const v = server.trim().replace(/\/+$/, ''); if (!/^https?:\/\/[^\s/]+$/.test(v)) { notify(l('Das ist keine gültige Adresse.', 'That is not a valid address.')); setServer(s.server); return } setServer(v); setFresh(null); void update({ phone: { server: v } }) }
  return (
    <div className="space-y-3" data-phone={on ? 'on' : 'off'}>
      <div className="divide-y divide-line/[0.06]">
        <Row title={l('Mit der App ntfy', 'With the ntfy app')} hint={l('Kostenlos, ohne Konto, für Android und iPhone.', 'Free, no account, for Android and iPhone.')}><Switch label="ntfy" checked={s.ntfy} onChange={async (ntfy) => { if (!ntfy || st.topic || (await topic())) void update({ phone: { ntfy } }) }} /></Row>
        {s.ntfy && st.url && st.topic && <div className="flex flex-wrap items-center gap-5 py-4" data-ntfy>
          <QrCode text={st.url} size={132} />
          <div className="min-w-[220px] flex-1 text-[13px]">
            <ol className="list-decimal space-y-1 pl-4 text-dim"><li>{l('Installiere die App „ntfy“ aus dem App Store oder Play Store.', 'Install the “ntfy” app from the App Store or Play Store.')}</li><li>{l('Tippe auf „+“ und trage dieses Thema ein:', 'Tap “+” and enter this topic:')}</li></ol>
            <div className="mt-2 select-text break-all font-mono text-[13px] font-semibold">{st.topic}</div>
            <p className="mt-1.5 text-[12.5px] text-muted">{l('Wer das Thema kennt, liest mit. Gib es nicht weiter.', 'Anyone who knows the topic can read along. Keep it to yourself.')}</p>
            <div className="mt-3 flex flex-wrap gap-2"><Button size="sm" variant="ghost" onClick={() => { copyText(st.topic!).then(() => notify(l('Kopiert.', 'Copied.')), () => notify(l('Kopieren ging nicht.', 'Could not copy.'))) }}><Copy size={13} />{l('Kopieren', 'Copy')}</Button>
              <Button size="sm" variant="plain" onClick={async () => { if (await askConfirm(l('Neues Thema erzeugen? Dein Handy muss es danach neu abonnieren.', 'Create a new topic? Your phone has to subscribe again.'), { confirm: l('Neues Thema', 'New topic') })) void topic() }}><RefreshCw size={13} />{l('Neues Thema', 'New topic')}</Button></div>
          </div>
        </div>}
        <Row title={l('Als Discord-Nachricht', 'As a Discord message')} hint={st.bot ? l('Dein Bot schreibt dir direkt.', 'Your bot sends you a direct message.') : l('Richte zuerst oben den Discord-Bot ein.', 'Set up the Discord bot above first.')}><Switch label={l('Discord-Nachricht', 'Discord message')} checked={s.discord} disabled={!st.bot && !s.discord} onChange={(discord) => void update({ phone: { discord } })} /></Row>
        {s.discord && <Row title={l('An wen?', 'To whom?')} hint={st.people.length ? undefined : l('Schreibe einmal /status auf Discord, dann kennt dich der Bot.', 'Use /status once on Discord, then the bot knows you.')}><select className="field w-56" aria-label={l('Empfänger', 'Recipient')} value={s.discordUser} onChange={(e) => void update({ phone: { discordUser: e.target.value } })}><option value="">{l('Bitte wählen', 'Please choose')}</option>{s.discordUser && !st.people.some((p) => p.id === s.discordUser) && <option value={s.discordUser}>{s.discordUser}</option>}{st.people.map((p) => <option key={p.id} value={p.id}>{p.name}</option>)}</select></Row>}
      </div>
      {on && <>
        <div className="divide-y divide-line/[0.06]">
          {EVENTS.map((e) => <Row key={e} title={names[e][0]} hint={names[e][1]}><Switch label={names[e][0]} checked={s.events[e]} onChange={(v) => void update({ phone: { events: { [e]: v } } })} /></Row>)}
          <Row title={l('Ruhige Zeiten', 'Quiet hours')} hint={l('Dann melden sich nur Abstürze.', 'Only crashes get through then.')}><div className="flex flex-wrap items-center justify-end gap-2">{s.quiet.enabled && <><input type="time" value={s.quiet.from} aria-label={l('Ruhe von', 'Quiet from')} onChange={(e) => e.target.value && void update({ phone: { quiet: { from: e.target.value } } })} className="field w-[124px]" />–<input type="time" value={s.quiet.to} aria-label={l('Ruhe bis', 'Quiet until')} onChange={(e) => e.target.value && void update({ phone: { quiet: { to: e.target.value } } })} className="field w-[124px]" /></>}<Switch label={l('Ruhige Zeiten', 'Quiet hours')} checked={s.quiet.enabled} onChange={(enabled) => void update({ phone: { quiet: { enabled } } })} /></div></Row>
        </div>
        <Button variant="ghost" disabled={busy} onClick={async () => { setBusy(true); const ok = await act(async () => { await invoke('phone.test', 'update'); return true }); setBusy(false); if (ok) notify(l('Gesendet. Schau auf dein Handy.', 'Sent. Check your phone.')) }}><Send size={14} />{l('Testnachricht senden', 'Send test message')}</Button>
      </>}
      {s.ntfy && <Guide title={l('Eigener ntfy-Server', 'Your own ntfy server')}><p>{l('Normalerweise laufen die Nachrichten über ntfy.sh. Betreibst du ntfy selbst, trage hier deine Adresse ein.', 'Messages normally go through ntfy.sh. If you run ntfy yourself, enter your address here.')}</p><div className="flex flex-wrap gap-2"><input value={server} onChange={(e) => setServer(e.target.value)} aria-label={l('Adresse des ntfy-Servers', 'Address of the ntfy server')} className="field w-64 max-w-full" /><Button variant="ghost" disabled={server === s.server} onClick={saveServer}>{l('Übernehmen', 'Apply')}</Button></div></Guide>}
    </div>
  )
}
