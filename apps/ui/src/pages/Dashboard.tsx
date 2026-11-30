import { motion, AnimatePresence } from 'framer-motion'
import { Copy, FolderInput, Package, Plus, QrCode as QrIcon, Search, Server } from 'lucide-react'
import { Suspense, useCallback, useEffect, useMemo, useState } from 'react'
import type { JoinInfo } from '@trm/core'
import { lazyNamed } from '../lib/lazy'
const ImportDialog = lazyNamed(() => import('../components/ImportDialog'), 'ImportDialog')
const ModpackDialog = lazyNamed(() => import('../components/ModpackDialog'), 'ModpackDialog')
import { Button } from '../components/ui'
import { Console } from '../components/Console'
import { Counter } from '../components/Counter'
import { QrCode } from '../components/QrCode'
import { ServerCard } from '../components/ServerCard'
import { invoke } from '../lib/bridge'
import { useT } from '../lib/i18n'
import { useRenderCount } from '../lib/renderDebug'
import { useStore } from '../lib/store'

const EASE = [0.23, 1, 0.32, 1] as const

function Kpi({ label, children, tone, delay }: { label: string; children: React.ReactNode; tone?: 'accent'; delay: number }) {
  return (
    <motion.div initial={{ opacity: 0, y: 10 }} animate={{ opacity: 1, y: 0 }} transition={{ delay, duration: 0.3, ease: EASE }} className="hairline rounded-card bg-surface p-4">
      <div className="text-[12px] text-muted">{label}</div>
      <div className={`mt-1.5 font-display text-[30px] font-semibold leading-none tabular-nums ${tone === 'accent' ? 'text-accent' : ''}`}>{children}</div>
    </motion.div>
  )
}

function ago(ms: number, t: ReturnType<typeof useT>): string {
  const h = Math.floor((Date.now() - ms) / 3_600_000)
  if (h < 1) return t('dash.ago.min', { n: Math.max(1, Math.floor((Date.now() - ms) / 60_000)) })
  if (h < 48) return t('dash.ago.h', { n: h })
  return t('dash.ago.d', { n: Math.floor(h / 24) })
}

/** Beitritts-Adresse des fokussierten Servers mit Kopieren und QR-Code. */
function JoinCard({ id }: { id: string }) {
  const t = useT()
  const notify = useStore((s) => s.notify)
  const [join, setJoin] = useState<JoinInfo>({})
  const [qr, setQr] = useState(false)
  useEffect(() => { invoke('net.join', id).then(setJoin).catch(() => setJoin({})) }, [id])
  const main = join.java?.address ?? (join.bedrock ? `${join.bedrock.address}:${join.bedrock.port}` : '')
  return (
    <div className="hairline flex flex-col rounded-card bg-surface p-4">
      <div className="text-[12px] text-muted">{t('dash.join')}</div>
      {main ? <div className="mt-2 select-text break-all font-mono text-[19px] font-medium leading-snug">{main}</div> : <p className="mt-2 text-[13px] text-muted">{t('net.join.none')}</p>}
      {join.bedrock && join.java && <p className="mt-2 text-[12px] text-muted">Bedrock: {t('dash.join.same')}, Port {join.bedrock.port}</p>}
      <AnimatePresence initial={false}>{qr && main && <motion.div className="mt-3 overflow-hidden" initial={{ height: 0, opacity: 0 }} animate={{ height: 'auto', opacity: 1 }} exit={{ height: 0, opacity: 0 }}><QrCode text={main} /></motion.div>}</AnimatePresence>
      <div className="mt-auto grid grid-cols-2 gap-2 pt-4">
        <Button variant="ghost" disabled={!main} onClick={() => { void navigator.clipboard.writeText(main); notify(t('net.copied')) }}><Copy size={14} />{t('net.copy')}</Button>
        <Button variant="ghost" disabled={!main} onClick={() => setQr((v) => !v)}><QrIcon size={14} />{t('dash.join.qr')}</Button>
      </div>
    </div>
  )
}

/** Mittel der TPS laufender Server. Der Selektor liefert eine Zahl: Es rendert nur neu, wenn sich der Wert ändert. */
function TpsKpi() {
  useRenderCount('Dashboard.Tps')
  const tps = useStore((s) => {
    const list = Object.values(s.servers).filter((v) => v.status === 'running').map((v) => s.stats[v.id]?.at(-1)?.tps).filter((v): v is number => typeof v === 'number')
    return list.length ? Math.round((list.reduce((a, b) => a + b, 0) / list.length) * 10) / 10 : null
  })
  return tps === null ? <>–</> : <Counter value={tps} decimals={1} />
}

export function Dashboard() {
  useRenderCount('Dashboard')
  const t = useT()
  const servers = Object.values(useStore((s) => s.servers)).sort((a, b) => a.createdAt.localeCompare(b.createdAt))
  const info = useStore((s) => s.info)
  const setWizard = useStore((s) => s.setWizard)
  const setPalette = useStore((s) => s.setPalette)
  const packOpen = useStore((s) => s.packOpen)
  const [importOpen, setImportOpen] = useState(false)
  const setPackOpen = useStore((s) => s.setPack)
  const [focus, setFocus] = useState<string | null>(null)
  const onFocus = useCallback((id: string) => setFocus(id), [])
  const [lastBackup, setLastBackup] = useState<number | null>(null)

  const online = servers.filter((s) => s.status === 'running')
  const players = servers.reduce((n, s) => n + s.players.length, 0)
  const focused = servers.find((s) => s.id === focus) ?? online[0] ?? servers[0]
  const ids = servers.map((s) => s.id).join(',')

  useEffect(() => {
    let off = false
    void Promise.all(servers.map((s) => invoke('backups.list', s.id).catch(() => []))).then((all) => {
      if (!off) setLastBackup(all.flat().reduce((m, b) => Math.max(m, b.created), 0) || null)
    })
    return () => { off = true }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [ids])

  const hour = new Date().getHours()
  const greeting = hour < 11 ? t('dash.hi.morning') : hour < 18 ? t('dash.hi.day') : t('dash.hi.evening')
  const name = info?.userName ? info.userName.charAt(0).toUpperCase() + info.userName.slice(1) : ''
  const stopped = useMemo(() => servers.length === 0, [servers.length])

  return (
    <div className="mx-auto max-w-6xl p-8">
      <div className="mb-6 flex flex-wrap items-end justify-between gap-4">
        <div>
          <p className="text-[13px] text-muted">{greeting}{name ? `, ${name}` : ''}</p>
          <h1 className="mt-0.5 font-display text-[30px] font-semibold tracking-tight">{t('dash.title')}</h1>
        </div>
        <div className="flex flex-wrap gap-2">
          <Button variant="ghost" onClick={() => setPalette(true)}><Search size={14} strokeWidth={1.75} /><kbd className="rounded bg-line/10 px-1.5 py-0.5 font-mono text-[10.5px] text-muted">Strg K</kbd>{t('dash.search')}</Button>
          <Button variant="ghost" onClick={() => setImportOpen(true)}><FolderInput size={15} strokeWidth={1.75} />{t('im.open')}</Button>
          <Button variant="ghost" onClick={() => setPackOpen(true)}><Package size={15} strokeWidth={1.75} />{t('pack.open')}</Button>
          {!stopped && <Button onClick={() => setWizard(true)}><Plus size={15} strokeWidth={2} />{t('srv.new')}</Button>}
        </div>
      </div>

      <div className="mb-5 grid grid-cols-2 gap-4 lg:grid-cols-4">
        <Kpi label={t('dash.kpi.online')} delay={0}><Counter value={online.length} /> <span className="text-[18px] text-muted">/ {servers.length}</span></Kpi>
        <Kpi label={t('dash.kpi.players')} delay={0.04}><Counter value={players} /></Kpi>
        <Kpi label="Ø TPS" tone="accent" delay={0.08}><TpsKpi /></Kpi>
        <Kpi label={t('dash.kpi.backup')} delay={0.12}><span className="text-[26px]">{lastBackup ? ago(lastBackup, t) : t('dash.kpi.nobackup')}</span></Kpi>
      </div>

      {stopped ? (
        <motion.div initial={{ opacity: 0, y: 8 }} animate={{ opacity: 1, y: 0 }} transition={{ delay: 0.12, duration: 0.3, ease: EASE }} className="pixel-grid hairline grid place-items-center rounded-card px-6 py-16 text-center">
          <div className="max-w-sm">
            <div className="mx-auto mb-4 grid h-12 w-12 place-items-center rounded-ctl bg-accent/10 text-accent"><Server size={22} strokeWidth={1.5} /></div>
            <h2 className="font-display text-[17px] font-semibold">{t('dash.empty.title')}</h2>
            <p className="mt-2 text-[13px] leading-relaxed text-muted">{t('dash.empty.body')}</p>
            <Button className="mt-5" onClick={() => setWizard(true)}><Plus size={15} strokeWidth={2} />{t('srv.new')}</Button>
          </div>
        </motion.div>
      ) : (
        <>
          <div className="grid grid-cols-1 gap-4 md:grid-cols-2 xl:grid-cols-3">
            {servers.map((s, i) => <ServerCard key={s.id} s={s} index={i} focused={focused?.id === s.id && servers.length > 1} onFocus={onFocus} />)}
          </div>
          {focused && (
            <div className="mt-4 grid gap-4 lg:grid-cols-[1fr_320px]">
              <div className="hairline flex h-[300px] min-w-0 flex-col overflow-hidden rounded-card bg-[#07090B]">
                <div className="flex items-center justify-between border-b border-line/[0.06] px-4 py-2.5 text-[13px]"><span className="font-medium">{t('dash.console')} · {focused.name}</span><span className="text-[12px] text-muted">{focused.status === 'running' ? 'Live' : t('srv.status.stopped')}</span></div>
                <div className="min-h-0 flex-1"><Console server={focused} /></div>
              </div>
              <JoinCard id={focused.id} />
            </div>
          )}
        </>
      )}
      <Suspense fallback={null}>
        <AnimatePresence>{packOpen && <ModpackDialog onClose={() => setPackOpen(false)} />}</AnimatePresence>
        <AnimatePresence>{importOpen && <ImportDialog onClose={() => setImportOpen(false)} />}</AnimatePresence>
      </Suspense>
    </div>
  )
}
