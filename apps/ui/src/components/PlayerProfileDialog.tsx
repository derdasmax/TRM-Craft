import { Ban, LogOut, ShieldCheck } from 'lucide-react'
import { useEffect, useState } from 'react'
import type { PlayerProfile, ServerView } from '@trm/core'
import { Button, Dialog } from './ui'
import { Head } from './Head'
import { act, formatUptime } from '../lib/act'
import { askConfirm } from '../lib/ask'
import { invoke } from '../lib/bridge'
import { day, locale } from '../lib/format'

const DAYS = ['Mo', 'Di', 'Mi', 'Do', 'Fr', 'Sa', 'So']

function Bars({ values, labels, unit, id }: { values: number[]; labels: (i: number) => string; unit: string; id: string }) {
  const max = Math.max(1, ...values)
  return (
    <div className="flex h-24 items-end gap-[3px]" role="img" aria-label={id} data-bars={id}>
      {values.map((v, i) => (
        <div key={i} className="group relative flex h-full flex-1 flex-col justify-end" title={`${labels(i)}: ${Math.round(v)} ${unit}`}>
          <div className="w-full rounded-t-[3px] bg-accent/80 transition-[height] duration-300" style={{ height: `${Math.max(v > 0 ? 4 : 0, (v / max) * 100)}%` }} />
        </div>
      ))}
    </div>
  )
}
const Tile = ({ label, value }: { label: string; value: string }) => <div className="well px-3 py-2.5"><div className="text-[11.5px] text-muted">{label}</div><div className="mt-0.5 font-mono text-[14px] tabular-nums">{value}</div></div>

/** Profil eines Spielers: Spielzeit, Sitzungen, Tageszeiten, Wochentage, Status und Schnellaktionen. */
export function PlayerProfileDialog({ server, name, onClose }: { server: ServerView; name: string; onClose: () => void }) {
  const [p, setP] = useState<PlayerProfile | null | undefined>(undefined)
  useEffect(() => { let off = false; invoke('players.profile', { id: server.id, name }).then((r) => { if (!off) setP(r) }).catch(() => { if (!off) setP(null) }); return () => { off = true } }, [server.id, name])
  const live = server.status === 'running'
  const run = (action: 'kick' | 'ban' | 'op') => act(() => invoke('players.action', { id: server.id, action, name }))
  return (
    <Dialog label={`Profil von ${name}`} onClose={onClose} width={520} data-player-profile="">
      <div className="overflow-y-auto p-7">
        <div className="flex items-start gap-3">
          <Head name={name} size={52} />
          <div className="min-w-0 flex-1">
            <h2 className="truncate text-[20px] font-semibold">{name}</h2>
            {p && <div className="mt-1 flex flex-wrap gap-1.5 text-[11.5px]">
              {p.entry.online && <span className="rounded-full bg-accent/15 px-2 py-0.5 text-accent">online</span>}
              {p.flags.op && <span className="rounded-full bg-raised px-2 py-0.5">OP</span>}
              {p.flags.whitelisted && <span className="rounded-full bg-raised px-2 py-0.5">Whitelist</span>}
              {p.flags.banned && <span className="rounded-full bg-[rgb(var(--danger-fill)/0.14)] px-2 py-0.5 text-danger">gebannt</span>}
              <span className="rounded-full bg-raised px-2 py-0.5">Platz {p.rank} nach Spielzeit</span>
            </div>}
          </div>
        </div>
        {p === undefined && <p className="mt-6 text-[13px] text-muted">Wird geladen …</p>}
        {p === null && <p className="mt-6 text-[13px] text-muted">Zu diesem Spieler gibt es noch keine Daten.</p>}
        {p && (
          <div className="mt-5 space-y-5">
            <div className="grid grid-cols-2 gap-2 sm:grid-cols-3">
              <Tile label="Spielzeit gesamt" value={formatUptime(p.entry.playMs)} />
              <Tile label="Sitzungen" value={String(p.entry.sessions)} />
              <Tile label="Anteil aller Spieler" value={`${Math.round(p.share * 100)} %`} />
              <Tile label="Ø Sitzung" value={p.avgMs ? formatUptime(p.avgMs) : '–'} />
              <Tile label="Längste Sitzung" value={p.longestMs ? formatUptime(p.longestMs) : '–'} />
              <Tile label="Erstmals gesehen" value={day(p.entry.firstSeen)} />
            </div>
            <div><h3 className="mb-2 text-[12.5px] font-medium text-muted">Wann {name} spielt (Uhrzeit)</h3><Bars id="Spielzeit nach Uhrzeit" values={p.byHour} labels={(i) => `${i}:00 Uhr`} unit="Min." /><div className="mt-1 flex justify-between font-mono text-[10.5px] text-muted"><span>0</span><span>6</span><span>12</span><span>18</span><span>23 Uhr</span></div></div>
            <div><h3 className="mb-2 text-[12.5px] font-medium text-muted">Wochentage</h3><Bars id="Spielzeit nach Wochentag" values={p.byWeekday} labels={(i) => DAYS[i]!} unit="Min." /><div className="mt-1 flex justify-between font-mono text-[10.5px] text-muted">{DAYS.map((d) => <span key={d} className="flex-1 text-center">{d}</span>)}</div></div>
            {p.recent.length > 0 && <div><h3 className="mb-2 text-[12.5px] font-medium text-muted">Letzte Sitzungen</h3><ul className="space-y-1 text-[12.5px]">{p.recent.slice(0, 6).map((r) => <li key={r.start} className="flex justify-between"><span>{new Date(r.start).toLocaleString(locale(), { dateStyle: 'medium', timeStyle: 'short' })}</span><span className="font-mono text-muted">{formatUptime(r.end - r.start)}</span></li>)}</ul></div>}
            <div className="flex flex-wrap gap-2 border-t border-line/[0.08] pt-4">
              <Button variant="ghost" disabled={!live || !p.entry.online} onClick={() => run('kick')}><LogOut size={14} />Rauswerfen</Button>
              <Button variant="ghost" disabled={!live} onClick={() => void askConfirm(`${name} wirklich bannen? Der Spieler fliegt vom Server und kann nicht mehr beitreten.`, { confirm: 'Bannen', danger: true }).then((y) => { if (y) void run('ban') })}><Ban size={14} />Bannen</Button>
              <Button variant="ghost" disabled={!live} onClick={() => run('op')}><ShieldCheck size={14} />Zum OP machen</Button>
            </div>
          </div>
        )}
      </div>
    </Dialog>
  )
}
