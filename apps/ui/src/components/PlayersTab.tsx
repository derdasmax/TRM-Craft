import { Ban, Gamepad2, LogOut, Send, ShieldCheck, ShieldOff, UserPlus } from 'lucide-react'
import { useState } from 'react'
import clsx from 'clsx'
import type { PlayerAction, PlayerEntry, ServerView } from '@trm/core'
import { Head } from './Head'
import { Button } from './ui'
import { usePoll } from '../lib/poll'
import { askConfirm } from '../lib/ask'
import { act, formatUptime } from '../lib/act'
import { invoke } from '../lib/bridge'
import { LiveMap } from './LiveMap'
import { PlayerProfileDialog } from './PlayerProfileDialog'
import { LoadState } from './LoadState'
import { useLoad } from '../lib/load'
import { useT } from '../lib/i18n'
import { dateTime } from '../lib/format'

const field = 'field'
function ActionBtn({ icon: I, label, disabled, onClick }: { icon: typeof Ban; label: string; disabled: boolean; onClick: () => void }) {
  return <Button variant="ghost" disabled={disabled} onClick={onClick}><I size={14} strokeWidth={1.75} />{label}</Button>
}

export function PlayersTab({ server }: { server: ServerView }) {
  const t = useT()
  const [target, setTarget] = useState('')
  const [reason, setReason] = useState('')
  const [msg, setMsg] = useState('')
  const [mode, setMode] = useState('survival')
  const [tpTo, setTpTo] = useState('')
  const live = server.status === 'running'
  const [profile, setProfile] = useState<string | null>(null)

  const q = useLoad(() => invoke('players.list', server.id), [server.id, server.players.length], 'Spielerliste laden')
  const list: PlayerEntry[] = q.data ?? []
  // Alle 5 s aktualisieren, solange die Liste da und das Fenster zu sehen ist (nicht im Fehlerzustand, damit „Erneut versuchen“ nicht flackert).
  usePoll(async () => q.reload(), 5000, q.status === 'ready')

  const run = (action: PlayerAction, name: string, arg?: string) => act(() => invoke('players.action', { id: server.id, action, name, arg }))
  return (
    <div className="space-y-5">
      <LiveMap server={server} />
      <section className="card p-5">
        {!live && <p className="mb-3 text-[12.5px] text-warn">{t('pl.offline')}</p>}
        <div className="grid gap-3 c-sm:grid-cols-2">
          <label className="block"><span className="mb-1.5 block text-[12.5px] text-muted">{t('pl.name')}</span><input value={target} onChange={(e) => setTarget(e.target.value)} maxLength={32} className={clsx(field, 'w-full')} /></label>
          <label className="block"><span className="mb-1.5 block text-[12.5px] text-muted">{t('pl.reason')}</span><input value={reason} onChange={(e) => setReason(e.target.value)} maxLength={120} className={clsx(field, 'w-full')} /></label>
        </div>
        <div className="mt-3 flex flex-wrap gap-2">
          <Button variant="ghost" disabled={!live || !target.trim()} onClick={() => run('kick', target.trim(), reason || undefined)}><LogOut size={14} />{t('pl.kick')}</Button>
          <Button variant="danger" disabled={!live || !target.trim()} onClick={async () => { if (await askConfirm(t('ov.player.ban.ask', { n: target.trim() }), { confirm: t('pl.ban'), danger: true })) void run('ban', target.trim(), reason || undefined) }}><Ban size={14} />{t('pl.ban')}</Button>
          <ActionBtn icon={ShieldOff} label={t('pl.pardon')} disabled={!live || !target.trim()} onClick={() => run('pardon', target.trim())} />
          <ActionBtn icon={ShieldCheck} label={t('pl.op')} disabled={!live || !target.trim()} onClick={() => run('op', target.trim())} />
          <ActionBtn icon={ShieldOff} label={t('pl.deop')} disabled={!live || !target.trim()} onClick={() => run('deop', target.trim())} />
          <ActionBtn icon={UserPlus} label={t('pl.whitelist')} disabled={!live || !target.trim()} onClick={() => run('whitelistAdd', target.trim())} />
          <ActionBtn icon={UserPlus} label={t('pl.unwhitelist')} disabled={!live || !target.trim()} onClick={() => run('whitelistRemove', target.trim())} />
        </div>
        <div className="mt-3 flex flex-wrap items-end gap-2">
          <label className="block"><span className="mb-1.5 block text-[12.5px] text-muted">{t('pl.gamemode')}</span>
            <select value={mode} onChange={(e) => setMode(e.target.value)} className={clsx(field, 'w-36')}>{['survival', 'creative', 'adventure', 'spectator'].map((m) => <option key={m}>{m}</option>)}</select></label>
          <ActionBtn icon={Gamepad2} label={t('pl.gamemode')} disabled={!live || !target.trim()} onClick={() => run('gamemode', target.trim(), mode)} />
          <label className="block"><span className="mb-1.5 block text-[12.5px] text-muted">{t('pl.target')}</span><input value={tpTo} onChange={(e) => setTpTo(e.target.value)} className={clsx(field, 'w-36')} /></label>
          <Button variant="ghost" disabled={!live || !target.trim() || !tpTo.trim()} onClick={() => run('tp', target.trim(), tpTo.trim())}>{t('pl.tp')}</Button>
        </div>
        <form className="mt-4 flex gap-2" onSubmit={(e) => { e.preventDefault(); if (msg.trim()) void run('say', msg).then(() => setMsg('')) }}>
          <input value={msg} onChange={(e) => setMsg(e.target.value)} disabled={!live} placeholder={t('pl.say')} aria-label={t('pl.say')} maxLength={200} className={clsx(field, 'flex-1')} />
          <Button type="submit" disabled={!live || !msg.trim()}><Send size={14} />{t('pl.send')}</Button>
        </form>
      </section>

      {q.status !== 'ready' ? <LoadState q={q} /> : list.length === 0 ? <div className="empty px-6 py-10 text-center text-[13px] text-muted">{t('pl.empty')}</div> : (
        <ul className="card px-2 py-2">
          {list.map((p) => (
            <li key={p.name} className="flex items-center rounded-[13px] pr-2 hover:bg-line/[0.04]">
              <button onClick={() => setTarget(p.name)} className="no-drag flex min-w-0 flex-1 items-center gap-3 px-3 py-2 text-left">
                <Head name={p.name} size={34} />
                <div className="min-w-0 flex-1">
                  <div className="flex items-center gap-2 text-[13.5px] font-medium">{p.name}{p.online && <span className="rounded-full bg-accent/15 px-2 py-0.5 text-[11px] text-accent">{t('pl.online')}</span>}</div>
                  <div className="text-[12px] text-muted">{t('pl.sessions')}: {p.sessions} · {t('pl.lastSeen')}: {p.online ? t('pl.online') : dateTime(p.lastSeen)}</div>
                </div>
                <div className="text-right font-mono text-[12px] tabular-nums text-muted">{t('pl.playtime')}<br />{formatUptime(p.playMs)}</div>
              </button>
              <button aria-label={`Profil von ${p.name}`} data-open-profile={p.name} onClick={() => setProfile(p.name)} className="press no-drag shrink-0 rounded-full px-3 py-1.5 text-[12.5px] font-medium text-accent hover:bg-accent/10">Profil</button>
            </li>
          ))}
        </ul>
      )}
      {profile && <PlayerProfileDialog server={server} name={profile} onClose={() => setProfile(null)} />}
    </div>
  )
}
