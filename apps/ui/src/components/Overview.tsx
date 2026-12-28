import { Ban, Ellipsis, LogOut, MessageSquare, ShieldCheck, UserRound, Users } from 'lucide-react'
import { lazy, memo, Suspense, useState } from 'react'
import { LOADER_INFO, type PlayerAction, type ServerView } from '@trm/core'
import { act } from '../lib/act'
import { askConfirm, askText } from '../lib/ask'
import { invoke } from '../lib/bridge'
import { useT } from '../lib/i18n'
import { useStore } from '../lib/store'
import { Console } from './Console'
import { Counter } from './Counter'
import { Head } from './Head'
import { JoinCard } from './JoinCard'
import { HealthBadge } from './HealthBadge'
import { Kpi, Menu } from './ui'
import { num } from '../lib/format'

const Profile = lazy(() => import('./PlayerProfileDialog').then((m) => ({ default: m.PlayerProfileDialog })))

const Tps = memo(function Tps({ id, live }: { id: string; live: boolean }) {
  const t = useT()
  const tps = useStore((s) => s.stats[id]?.at(-1)?.tps)
  const on = live && typeof tps === 'number'
  return <Kpi label={t('pf.tps')} tone={!on ? undefined : tps >= 18 ? 'accent' : tps >= 14 ? 'warn' : 'danger'} sub={on ? t(tps >= 18 ? 'ov.tps.good' : tps >= 14 ? 'ov.tps.ok' : 'ov.tps.bad') : t('ov.tps.none')}>{on ? <Counter value={tps} decimals={1} /> : '–'}</Kpi>
})
const Ram = memo(function Ram({ s, live }: { s: ServerView; live: boolean }) {
  const t = useT()
  const ram = useStore((x) => x.stats[s.id]?.at(-1)?.ramMb)
  const cpu = useStore((x) => x.stats[s.id]?.at(-1)?.cpu)
  const on = live && ram !== undefined
  return <Kpi label="RAM" sub={on && cpu !== undefined ? <>CPU <Counter value={cpu} /> %</> : s.edition === 'java' ? t('ov.ram.max', { n: num(s.ramMb / 1024, 0) }) : undefined}>{on ? <><Counter value={ram / 1024} decimals={1} /> <span className="text-[18px] font-semibold text-muted">{s.edition === 'java' ? t('perf.of', { n: num(s.ramMb / 1024, 0) }) : 'GB'}</span></> : '–'}</Kpi>
})
const HealthKpi = memo(function HealthKpi({ id }: { id: string }) {
  const t = useT()
  const h = useStore((s) => s.health[id])
  const bad = h?.reasons.filter((r) => r.level !== 'ok').length ?? 0
  return <Kpi label={t('ov.health')} tone={h?.level === 'red' ? 'danger' : h?.level === 'yellow' ? 'warn' : h?.level === 'green' ? 'accent' : undefined} sub={h ? (bad ? h.reasons.find((r) => r.level !== 'ok')?.text : t('ov.health.fine')) : undefined}>{h?.label ?? '–'}</Kpi>
})

/** Wer gerade spielt, mit den wichtigsten Handgriffen hinter „···“. */
const OnlineList = memo(function OnlineList({ server }: { server: ServerView }) {
  const t = useT()
  const setTab = useStore((s) => s.setServerTab)
  const [profile, setProfile] = useState<string | null>(null)
  const run = (action: PlayerAction, name: string, arg?: string) => act(() => invoke('players.action', { id: server.id, action, name, arg }))
  const live = server.status === 'running'
  return (
    <section className="card flex min-h-[190px] flex-col px-2 pb-2 pt-4" data-online>
      <header className="flex items-center justify-between px-3 pb-1.5"><h2 className="text-[14px] font-semibold">{t('ov.online')} {live && <span className="font-medium text-muted">{server.players.length}</span>}</h2>{!LOADER_INFO[server.loader].proxy && <button onClick={() => setTab('players')} className="no-drag text-[12.5px] font-medium text-accent hover:underline">{t('ov.players.all')}</button>}</header>
      {server.players.length === 0
        ? <div className="grid flex-1 place-items-center px-4 text-center text-[13px] text-muted"><div><Users size={22} strokeWidth={1.5} className="mx-auto mb-2 opacity-70" />{t(live ? 'ov.players.none' : 'ov.players.off')}</div></div>
        : <ul className="max-h-[300px] overflow-y-auto">{server.players.map((p) => (
          <li key={p} className="flex items-center gap-3 rounded-[13px] px-3 py-1.5 hover:bg-line/[0.05]">
            <Head name={p} size={30} />
            <span className="min-w-0 flex-1 truncate text-[13.5px] font-medium">{p}</span>
            <Menu label={t('ov.player.menu', { n: p })} width={200} trigger={(m) => <button type="button" {...m} data-player-menu className="press no-drag grid h-8 w-8 place-items-center rounded-full text-muted hover:bg-line/10 hover:text-fg"><Ellipsis size={17} strokeWidth={2} /></button>} items={[
              { label: t('ov.player.profile'), icon: UserRound, onSelect: () => setProfile(p) },
              { label: t('ov.player.tell'), icon: MessageSquare, onSelect: () => { void askText(t('ov.player.tell.title', { n: p }), '', { confirm: t('con.send') }).then((m) => { if (m) void act(() => invoke('servers.command', { id: server.id, command: `tell ${p} ${m}` })) }) } },
              { label: t('pl.op'), icon: ShieldCheck, onSelect: () => void run('op', p) },
              { label: t('pl.kick'), icon: LogOut, onSelect: () => void run('kick', p) },
              { label: t('pl.ban'), icon: Ban, danger: true, onSelect: () => { void askConfirm(t('ov.player.ban.ask', { n: p }), { confirm: t('pl.ban'), danger: true }).then((y) => { if (y) void run('ban', p) }) } },
            ]} />
          </li>))}</ul>}
      {profile && <Suspense fallback={null}><Profile server={server} name={profile} onClose={() => setProfile(null)} /></Suspense>}
    </section>
  )
})

/** Startseite eines Servers: vier Zahlen, die Konsole und wer online ist. */
export function Overview({ server }: { server: ServerView }) {
  const t = useT()
  const live = server.status === 'running'
  const proxy = LOADER_INFO[server.loader].proxy
  return (
    <div className="grid grid-cols-12 gap-3.5 c-md:gap-4" data-overview>
      <div className="col-span-6 c-md:col-span-3"><Kpi label={t('srv.players')} sub={live ? (server.players.length ? t('ov.players.now') : t('ov.players.empty')) : t('ov.off')}>{live ? <><Counter value={server.players.length} />{server.maxPlayers ? <span className="text-[18px] font-semibold text-muted"> {t('dash.of', { n: server.maxPlayers })}</span> : null}</> : '–'}</Kpi></div>
      <div className="col-span-6 c-md:col-span-3"><Tps id={server.id} live={live && !proxy} /></div>
      <div className="col-span-6 c-md:col-span-3"><Ram s={server} live={live} /></div>
      <div className="relative col-span-6 c-md:col-span-3"><HealthKpi id={server.id} /><div className="absolute right-3 top-2.5"><HealthBadge id={server.id} /></div></div>
      <div className="relative col-span-12 h-[420px] min-w-0 c-lg:col-span-8 c-lg:h-auto c-lg:min-h-[420px]"><Console server={server} /></div>
      <div className="col-span-12 grid min-w-0 content-start gap-3.5 c-sm:grid-cols-2 c-md:gap-4 c-lg:col-span-4 c-lg:grid-cols-1"><OnlineList server={server} /><JoinCard id={server.id} className="!h-auto min-h-[160px]" /></div>
    </div>
  )
}
