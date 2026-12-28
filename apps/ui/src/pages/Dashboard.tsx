import clsx from 'clsx'
import { FolderInput, GripVertical, Package, Plus, Server } from 'lucide-react'
import { memo, useCallback, useEffect, useState, type ReactNode } from 'react'
import { Button, Empty, Kpi, PageHead } from '../components/ui'
import { Counter } from '../components/Counter'
import { HintCard } from '../components/HintCard'
import { JoinCard } from '../components/JoinCard'
import { LiveMap } from '../components/LiveMap'
import { ServerRow } from '../components/ServerRow'
import { invoke } from '../lib/bridge'
import { useT } from '../lib/i18n'
import { useRenderCount } from '../lib/renderDebug'
import { useServerIds } from '../lib/servers'
import { useStore } from '../lib/store'
import { tileOrder, useTiles } from '../lib/useTiles'

/** Alle Kacheln in der Standardreihenfolge mit ihrer Breite im 12-Spalten-Raster. */
const TILES: Record<string, string> = {
  'kpi.online': 'col-span-6 c-md:col-span-3',
  'kpi.players': 'col-span-6 c-md:col-span-3',
  'kpi.tps': 'col-span-6 c-md:col-span-3',
  'kpi.backup': 'col-span-6 c-md:col-span-3',
  map: 'col-span-12 c-md:col-span-7 c-lg:col-span-8 c-md:row-span-2',
  join: 'col-span-12 c-sm:col-span-6 c-md:col-span-5 c-lg:col-span-4',
  hint: 'col-span-12 c-sm:col-span-6 c-md:col-span-5 c-lg:col-span-4',
  servers: 'col-span-12',
}
const IDS = Object.keys(TILES)

export function ago(ms: number, t: ReturnType<typeof useT>, now = Date.now()): string {
  const min = Math.max(0, now - ms) / 60_000
  if (min < 1) return t('dash.ago.now')
  if (min < 60) return t('dash.ago.min', { n: Math.floor(min) })
  if (min < 48 * 60) return t('dash.ago.h', { n: Math.floor(min / 60) })
  return t('dash.ago.d', { n: Math.floor(min / 1440) })
}

/** Mittel der TPS laufender Server. Der Selektor liefert eine Zahl: Es rendert nur neu, wenn sich der Wert ändert. */
const TpsKpi = memo(function TpsKpi() {
  useRenderCount('Dashboard.Tps')
  const t = useT()
  const tps = useStore((s) => {
    const list = Object.values(s.servers).filter((v) => v.status === 'running').map((v) => s.stats[v.id]?.at(-1)?.tps).filter((v): v is number => typeof v === 'number')
    return list.length ? Math.round((list.reduce((a, b) => a + b, 0) / list.length) * 10) / 10 : null
  })
  return <Kpi label={t('dash.kpi.tps')} tone={tps === null ? undefined : tps >= 18 ? 'accent' : tps >= 14 ? 'warn' : 'danger'}>{tps === null ? '–' : <Counter value={tps} decimals={1} />}</Kpi>
})

const OnlineKpi = memo(function OnlineKpi() {
  const t = useT()
  const up = useStore((s) => Object.values(s.servers).filter((v) => v.status === 'running').length)
  const all = useStore((s) => Object.keys(s.servers).length)
  return <Kpi label={t('dash.kpi.online')}><Counter value={up} /> <span className="text-[18px] font-semibold text-muted">{t('dash.of', { n: all })}</span></Kpi>
})
const PlayersKpi = memo(function PlayersKpi() {
  const t = useT()
  const n = useStore((s) => Object.values(s.servers).reduce((a, v) => a + v.players.length, 0))
  return <Kpi label={t('dash.kpi.players')}><Counter value={n} /></Kpi>
})
const BackupKpi = memo(function BackupKpi() {
  const t = useT()
  const ids = useServerIds()
  const visible = useStore((s) => s.visible)
  const [last, setLast] = useState<number | null>(null)
  useEffect(() => {
    if (!visible) return
    let off = false
    void Promise.all(ids.map((id) => invoke('backups.list', id).catch(() => []))).then((all) => { if (!off) setLast(all.flat().reduce((m, b) => Math.max(m, b.created), 0) || null) })
    return () => { off = true }
  }, [ids, visible])
  // „vor 3 min“ soll auch stimmen, wenn die Seite lange offen steht.
  const [, tick] = useState(0)
  useEffect(() => { if (!last || !visible) return; const i = setInterval(() => tick((n) => n + 1), 60_000); return () => clearInterval(i) }, [last, visible])
  return <Kpi label={t('dash.kpi.backup')}>{last ? ago(last, t) : <span className="text-muted">{t('dash.kpi.nobackup')}</span>}</Kpi>
})

/** Der Server, um den es auf dem Dashboard geht: der gewählte, sonst der erste laufende, sonst der erste. */
function useFocus(): string | null {
  return useStore((s) => {
    const list = Object.values(s.servers).sort((a, b) => a.createdAt.localeCompare(b.createdAt))
    const up = list.filter((x) => x.status === 'running')
    const sel = s.selected ? s.servers[s.selected] : undefined
    return (sel && (sel.status === 'running' || !up.length) ? sel : up.sort((a, b) => b.players.length - a.players.length)[0] ?? list[0])?.id ?? null
  })
}

const MapTile = memo(function MapTile() {
  const id = useFocus()
  const s = useStore((x) => (id ? x.servers[id] : undefined))
  return s ? <div className="h-full" data-dashboard-map><LiveMap key={s.id} server={s} fill /></div> : null
})
const JoinTile = memo(function JoinTile() { const id = useFocus(); return id ? <JoinCard id={id} /> : null })
const ServersTile = memo(function ServersTile() {
  const t = useT()
  const ids = useServerIds()
  return <div className="card px-2.5 pb-2.5 pt-4"><h2 className="t-label px-3 pb-1.5">{t('dash.title')}</h2><ul>{ids.map((id) => <ServerRow key={id} id={id} />)}</ul></div>
})

const CONTENT: Record<string, ReactNode> = { 'kpi.online': <OnlineKpi />, 'kpi.players': <PlayersKpi />, 'kpi.tps': <TpsKpi />, 'kpi.backup': <BackupKpi />, map: <MapTile />, join: <JoinTile />, hint: <HintCard />, servers: <ServersTile /> }

function Tiles() {
  const t = useT()
  const saved = useStore((s) => s.settings.ui.tiles)
  const update = useStore((s) => s.update)
  const save = useCallback((tiles: string[]) => { void update({ ui: { tiles } }) }, [update])
  const { host, order, dragging, onPointerDown, onKeyDown } = useTiles(tileOrder(saved, IDS), save)
  return (
    <div ref={host} className="relative grid grid-flow-row-dense grid-cols-12 gap-3.5 c-md:gap-4" data-tiles data-bento>
      {order.map((id) => (
        <div key={id} data-tile={id} onPointerDown={onPointerDown(id)} className={clsx('group/tile relative min-w-0', TILES[id], dragging === id ? 'z-30 cursor-grabbing rounded-card shadow-[var(--pop-shadow)]' : 'touch-pan-y')}>
          {CONTENT[id]}
          <button data-tile-grip aria-label={t('dash.move', { n: t(`tile.${id}` as 'tile.map') })} title={t('dash.move.hint')} onKeyDown={onKeyDown(id)} className="no-drag absolute -left-1 top-1/2 z-20 grid h-8 w-4 -translate-y-1/2 cursor-grab place-items-center rounded-full bg-raised text-dim opacity-0 shadow-md focus-visible:opacity-100 group-hover/tile:opacity-100"><GripVertical size={12} strokeWidth={2} /></button>
        </div>
      ))}
    </div>
  )
}

export function Dashboard() {
  useRenderCount('Dashboard')
  const t = useT()
  const ids = useServerIds()
  const user = useStore((s) => s.info?.userName)
  const lang = useStore((s) => s.settings.language)
  const setWizard = useStore((s) => s.setWizard)
  const setPack = useStore((s) => s.setPack)
  const setImport = useStore((s) => s.setImport)
  const now = new Date()
  const hour = now.getHours()
  const greeting = t(hour < 5 ? 'dash.hi.evening' : hour < 11 ? 'dash.hi.morning' : hour < 18 ? 'dash.hi.day' : 'dash.hi.evening')
  const name = user ? user.charAt(0).toUpperCase() + user.slice(1) : ''
  return (
    <div className="page-pad mx-auto max-w-[1320px]">
      <p className="mb-1 text-[13px] font-medium text-muted">{now.toLocaleDateString(lang === 'de' ? 'de-DE' : 'en-GB', { weekday: 'long', day: 'numeric', month: 'long' })}</p>
      <PageHead title={`${greeting}${name ? `, ${name}` : ''}`}>
        <Button variant="ghost" onClick={() => setImport(true)}><FolderInput size={15} strokeWidth={1.9} />{t('im.open')}</Button>
        <Button variant="ghost" onClick={() => setPack(true)}><Package size={15} strokeWidth={1.9} />{t('pack.open')}</Button>
      </PageHead>
      {ids.length ? <Tiles /> : (
        <Empty icon={Server} title={t('dash.empty.title')} action={<Button size="lg" onClick={() => setWizard(true)}><Plus size={16} strokeWidth={2.2} />{t('srv.new')}</Button>}>{t('dash.empty.body')}</Empty>
      )}
    </div>
  )
}
