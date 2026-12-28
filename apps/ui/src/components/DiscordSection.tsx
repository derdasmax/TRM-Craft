import clsx from 'clsx'
import { ExternalLink, Send } from 'lucide-react'
import { useCallback } from 'react'
import type { AppEvents, NamedId } from '@trm/core'
import { act } from '../lib/act'
import { invoke } from '../lib/bridge'
import { useDuo } from '../lib/duo'
import { useLive } from '../lib/live'
import { useServerIds } from '../lib/servers'
import { useStore } from '../lib/store'
import { Guide } from './Guide'
import { LoadState } from './LoadState'
import { SecretField } from './SecretField'
import { Button, Row, Switch } from './ui'

const openUrl = (u: string) => void act(() => invoke('shell.openExternal', u))

function Pick({ value, onChange, list, none, label }: { value: string; onChange: (v: string) => void; list: NamedId[]; none: string; label: string }) {
  return <select className="field w-56 max-w-full" aria-label={label} value={list.some((x) => x.id === value) ? value : ''} onChange={(e) => onChange(e.target.value)}><option value="">{none}</option>{list.map((x) => <option key={x.id} value={x.id}>{x.name}</option>)}</select>
}
/** Rollen zum An- und Abwählen. */
function Roles({ list, value, onChange, label }: { list: NamedId[]; value: string[]; onChange: (v: string[]) => void; label: string }) {
  return <div role="group" aria-label={label} className="flex max-h-32 flex-wrap gap-1.5 overflow-y-auto">{list.map((r) => { const on = value.includes(r.id); return <button key={r.id} type="button" aria-pressed={on} onClick={() => onChange(on ? value.filter((x) => x !== r.id) : [...value, r.id].slice(0, 25))} className={clsx('press no-drag rounded-full px-3 py-1 text-[12.5px] font-medium', on ? 'bg-accent text-accent-fg' : 'bg-line/[0.07] text-dim hover:bg-line/[0.12]')}>{r.name}</button> })}</div>
}
function Bridge({ id, channels, value, onChange, none }: { id: string; channels: NamedId[]; value: string; onChange: (v: string) => void; none: string }) {
  const name = useStore((s) => s.servers[id]?.name)
  return name ? <Row title={name}><Pick label={name} value={value} onChange={onChange} none={none} list={channels.map((c) => ({ ...c, name: `#${c.name}` }))} /></Row> : null
}

/** Der Discord-Bot: Token, Einladung, Rechte, Status-Nachricht und Chat-Brücke. */
export function DiscordSection() {
  const l = useDuo()
  const s = useStore((x) => x.settings.discord)
  const update = useStore((x) => x.update)
  const notify = useStore((x) => x.notify)
  const ids = useServerIds()
  const pick = useCallback((p: AppEvents['discord.state']) => p, [])
  const q = useLive(() => invoke('discord.state'), [], 'discord.state', pick, l('Discord laden', 'Loading Discord'))
  if (!q.data) return <LoadState q={q} />
  const d = q.data
  const guild = d.guilds.find((g) => g.id === s.guild) ?? d.guilds.find((g) => g.id === d.guild)
  const reconnect = async () => { const r = await act(() => invoke('discord.reconnect')); if (r) q.set(r) }
  const tone = d.phase === 'online' ? 'bg-accent' : d.phase === 'connecting' ? 'bg-warn' : d.phase === 'error' ? 'bg-danger' : 'bg-muted'
  const text = d.phase === 'online' ? `${l('Online als', 'Online as')} ${d.bot?.name ?? 'Bot'}` : d.phase === 'connecting' ? l('Verbindet …', 'Connecting …') : d.phase === 'error' ? (d.error ?? l('Fehler', 'Error')) : l('Aus', 'Off')
  const none = l('Keiner', 'None')
  return (
    <div className="space-y-3" data-discord={d.phase}>
      <div className="divide-y divide-line/[0.06]">
        <Row title={l('Bot einschalten', 'Turn on the bot')} hint={l('Zeigt Status, Spieler und Adresse und startet oder stoppt Server per Befehl.', 'Shows status, players and address and starts or stops servers by command.')}><Switch label={l('Discord-Bot', 'Discord bot')} checked={s.enabled} onChange={(enabled) => void update({ discord: { enabled } })} /></Row>
        <Row title={l('Bot-Token', 'Bot token')} hint={l('Liegt verschlüsselt im Schlüsselbund deines Systems.', 'Stored encrypted in your system keychain.')}><SecretField name="discord-bot" label={l('Bot-Token', 'Bot token')} onChange={(has) => { if (has && !s.enabled) void update({ discord: { enabled: true } }); else void reconnect() }} /></Row>
        <Row title={l('Verbindung', 'Connection')}><span role="status" className="flex min-w-0 flex-wrap items-center justify-end gap-x-3 gap-y-1.5 text-[13px]"><span className="flex min-w-0 items-center gap-2"><span className={clsx('h-2 w-2 shrink-0 rounded-full', tone)} aria-hidden /><span className="min-w-0">{text}</span></span>{d.phase === 'error' && <Button size="sm" variant="ghost" onClick={() => void reconnect()}>{l('Erneut verbinden', 'Reconnect')}</Button>}</span></Row>
      </div>
      <Guide title={l('So richtest du den Bot ein', 'How to set up the bot')} open={!d.configured}>
        <ol>
          <li>{l('Öffne das Developer Portal, klicke auf „New Application“ und gib dem Bot einen Namen.', 'Open the Developer Portal, click “New Application” and name your bot.')}</li>
          <li>{l('Links auf „Bot“: Klicke auf „Reset Token“, kopiere den Token und füge ihn hier ein.', 'Under “Bot”: click “Reset Token”, copy the token and paste it here.')}</li>
          <li>{l('Für die Chat-Brücke: Schalte auf derselben Seite „Message Content Intent“ ein.', 'For the chat bridge: turn on “Message Content Intent” on the same page.')}</li>
          <li>{l('Lade den Bot mit dem Knopf unten auf deinen Discord-Server ein.', 'Invite the bot to your Discord server with the button below.')}</li>
        </ol>
        <Button size="sm" variant="ghost" onClick={() => openUrl('https://discord.com/developers/applications')}><ExternalLink size={13} />Developer Portal</Button>
      </Guide>
      {d.invite && <div className="flex flex-wrap items-center justify-between gap-3 rounded-tile bg-line/[0.05] px-4 py-3 text-[13px]"><span>{d.guilds.length ? `${l('Der Bot ist auf', 'The bot is on')}: ${d.guilds.map((g) => g.name).join(', ')}` : l('Der Bot ist noch auf keinem Discord-Server.', 'The bot is not on any Discord server yet.')}</span><Button size="sm" variant={d.guilds.length ? 'ghost' : 'primary'} onClick={() => openUrl(d.invite!)}><ExternalLink size={13} />{l('Bot einladen', 'Invite bot')}</Button></div>}
      {guild && <div className="divide-y divide-line/[0.06]" data-discord-guild>
        {d.guilds.length > 1 && <Row title={l('Discord-Server', 'Discord server')} hint={l('Nur hier antwortet der Bot.', 'The bot only answers here.')}><Pick label={l('Discord-Server', 'Discord server')} value={guild.id} onChange={(v) => void update({ discord: { guild: v, viewRoles: [], controlRoles: [], statusChannel: '', bridges: {} } })} none={l('Automatisch', 'Automatic')} list={d.guilds} /></Row>}
        <div className="py-3.5"><div className="text-[13.5px] font-medium">{l('Wer darf Server starten und stoppen?', 'Who may start and stop servers?')}</div><p className="mb-2.5 mt-0.5 text-[12.5px] text-muted">{s.controlRoles.length ? l('Nur diese Rollen.', 'Only these roles.') : l('Keine Rolle gewählt: Nur wer den Discord-Server verwaltet.', 'No role selected: only people who manage the Discord server.')}</p><Roles label={l('Start und Stopp', 'Start and stop')} list={guild.roles} value={s.controlRoles} onChange={(controlRoles) => void update({ discord: { controlRoles } })} /></div>
        <div className="py-3.5"><div className="text-[13.5px] font-medium">{l('Wer darf Status, Spieler und Adresse sehen?', 'Who may see status, players and address?')}</div><p className="mb-2.5 mt-0.5 text-[12.5px] text-muted">{s.viewRoles.length ? l('Nur diese Rollen und alle, die starten dürfen.', 'Only these roles and everyone who may start servers.') : l('Keine Rolle gewählt: alle auf diesem Discord-Server.', 'No role selected: everyone on this Discord server.')}</p><Roles label={l('Ansehen', 'View')} list={guild.roles} value={s.viewRoles} onChange={(viewRoles) => void update({ discord: { viewRoles } })} /></div>
        <Row title={l('Live-Status in einem Kanal', 'Live status in a channel')} hint={l('Eine Nachricht, die sich von selbst aktualisiert.', 'One message that updates itself.')}><div className="flex flex-wrap items-center justify-end gap-2"><Pick label={l('Status-Kanal', 'Status channel')} value={s.statusChannel} onChange={(statusChannel) => void update({ discord: { statusChannel } })} none={none} list={guild.channels.map((c) => ({ ...c, name: `#${c.name}` }))} />{s.statusChannel && <Button size="sm" variant="ghost" onClick={async () => { if (await act(async () => { await invoke('discord.test', s.statusChannel); return true })) notify(l('Testnachricht gesendet.', 'Test message sent.')) }}><Send size={13} />{l('Testen', 'Test')}</Button>}</div></Row>
        {ids.length > 0 && <div className="py-3.5"><div className="text-[13.5px] font-medium">{l('Chat-Brücke', 'Chat bridge')}</div><p className="mb-1 mt-0.5 text-[12.5px] text-muted">{l('Verbindet den Chat im Spiel mit einem Discord-Kanal, in beide Richtungen.', 'Connects in-game chat with a Discord channel, both ways.')}</p>{ids.map((id) => <Bridge key={id} id={id} channels={guild.channels} none={none} value={s.bridges[id] ?? ''} onChange={(v) => { const bridges = { ...s.bridges }; if (v) bridges[id] = v; else delete bridges[id]; void update({ discord: { bridges } }) }} />)}</div>}
      </div>}
      <p className="text-[12.5px] text-muted">{l('Befehle in Discord', 'Commands in Discord')}: <span className="select-text font-mono">/status /spieler /adresse /start /stop</span></p>
    </div>
  )
}
