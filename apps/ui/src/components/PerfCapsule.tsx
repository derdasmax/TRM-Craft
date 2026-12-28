import clsx from 'clsx'
import { BatteryCharging, BatteryMedium, HardDrive, Plug, Stethoscope, Thermometer, Upload, type LucideIcon } from 'lucide-react'
import { memo, useCallback, useEffect, useRef, useState } from 'react'
import { invoke } from '../lib/bridge'
import { num } from '../lib/format'
import { useT } from '../lib/i18n'
import { useRenderCount } from '../lib/renderDebug'
import { useStore } from '../lib/store'
import { useServerIds } from '../lib/servers'
import { Counter } from './Counter'
import { Button, Popover } from './ui'

const stroke = (v: number, normal: string) => (v >= 92 ? 'rgb(var(--danger))' : v >= 78 ? 'rgb(var(--warn))' : normal)

/**
 * Ring von oben im Uhrzeigersinn. Nur der Strichversatz ändert sich, weich per CSS. `calm` ist für die dauernd sichtbare
 * Kapsel: Bei 18 Pixeln sieht man den Übergang nicht, er kostet im Leerlauf aber bis zu 5 % eines Kerns. Dort wird nur gesetzt.
 */
export function Ring({ calm, value, size, width, color, children, label }: { calm?: boolean; value: number; size: number; width: number; color: string; children?: React.ReactNode; label: string }) {
  const r = (size - width) / 2
  const c = 2 * Math.PI * r
  const v = Math.max(0, Math.min(100, value))
  return (
    <span className="relative grid shrink-0 place-items-center" style={{ width: size, height: size }} role="img" aria-label={`${label}: ${Math.round(v)} %`}>
      <svg width={size} height={size} viewBox={`0 0 ${size} ${size}`} className="absolute inset-0 -rotate-90" fill="none" strokeWidth={width} strokeLinecap="round">
        <circle cx={size / 2} cy={size / 2} r={r} stroke="rgb(var(--line) / 0.12)" />
        <circle cx={size / 2} cy={size / 2} r={r} stroke={stroke(v, color)} strokeDasharray={c} strokeDashoffset={c * (1 - v / 100)} style={{ transition: calm ? 'none' : 'stroke-dashoffset 700ms cubic-bezier(0.22, 0.9, 0.24, 1), stroke 300ms ease' }} />
      </svg>
      {children}
    </span>
  )
}

const CPU = 'rgb(var(--accent))'
const RAM = 'rgb(var(--accent-2))'

function Line({ icon: Icon, label, children }: { icon: LucideIcon; label: string; children: React.ReactNode }) {
  return <div className="flex h-8 items-center gap-2.5 text-[13px]"><Icon size={15} strokeWidth={1.8} className="text-muted" /><span className="flex-1 text-dim">{label}</span><span className="font-semibold tabular-nums">{children}</span></div>
}

const ServerLoad = memo(function ServerLoad({ id }: { id: string }) {
  const name = useStore((s) => (s.servers[id]?.status === 'running' ? s.servers[id]!.name : null))
  const ram = useStore((s) => s.stats[id]?.at(-1)?.ramMb)
  const cpu = useStore((s) => s.stats[id]?.at(-1)?.cpu)
  if (name === null) return null
  return (
    <div className="flex h-8 items-center gap-2.5 text-[13px]" data-perf-server>
      <span className="ml-1 mr-1 h-1.5 w-1.5 rounded-full bg-accent" aria-hidden /><span className="min-w-0 flex-1 truncate text-dim">{name}</span>
      <span className="tabular-nums text-muted">{cpu === undefined ? '–' : <><Counter value={cpu} /> %</>}</span>
      <span className="w-[62px] text-right font-semibold tabular-nums">{ram === undefined ? '–' : <><Counter value={ram / 1024} decimals={1} /> GB</>}</span>
    </div>
  )
})

/** Inhalt der Fläche. Er hört selbst auf die Werte, damit die Fläche beim Aktualisieren nie neu aufgebaut wird. */
function PerfDetails({ onClose }: { onClose: () => void }) {
  const t = useT()
  const u = useStore((s) => s.usage)
  const setPage = useStore((s) => s.setPage)
  const ids = useServerIds()
  useEffect(() => {
    const say = (on: boolean) => { void invoke('window.usageDetails', on).catch(() => {}) }
    say(true)
    return () => say(false)
  }, [])
  if (!u) return null
  const gb = (mb: number) => mb / 1024
  return (
    <div className="p-4">
      <div className="mb-3.5 text-[14px] font-semibold">{t('perf.title')}</div>
      <div className="mb-3 grid grid-cols-2 gap-2">
        <div className="flex flex-col items-center gap-2 rounded-[14px] bg-line/[0.05] py-3.5"><Ring value={u.cpu} size={74} width={7} color={CPU} label="CPU"><span className="text-[17px] font-bold tabular-nums tracking-tight"><Counter value={u.cpu} /><span className="text-[11px] font-semibold text-muted"> %</span></span></Ring><span className="text-[12px] text-muted">CPU</span></div>
        <div className="flex flex-col items-center gap-2 rounded-[14px] bg-line/[0.05] py-3.5"><Ring value={(u.ramUsedMb / u.ramTotalMb) * 100} size={74} width={7} color={RAM} label="RAM"><span className="text-[17px] font-bold tabular-nums tracking-tight"><Counter value={gb(u.ramUsedMb)} decimals={1} /></span></Ring><span className="text-[12px] text-muted">RAM · {t('perf.of', { n: Math.round(gb(u.ramTotalMb)) })}</span></div>
      </div>
      {u.diskFreeGb !== undefined && <Line icon={HardDrive} label={t('perf.disk')}>{u.diskFreeGb} GB</Line>}
      {u.uploadMbit !== undefined && <Line icon={Upload} label={t('perf.upload')}><Counter value={u.uploadMbit} decimals={1} /> Mbit/s</Line>}
      {u.battery && <Line icon={u.battery.plugged ? BatteryCharging : BatteryMedium} label={t(u.battery.plugged ? 'perf.plugged' : 'perf.battery')}><Counter value={u.battery.percent} /> %</Line>}
      {!u.battery && u.diskFreeGb !== undefined && <Line icon={Plug} label={t('perf.power')}>{t('perf.mains')}</Line>}
      {u.temperature !== undefined && <Line icon={Thermometer} label={t('perf.temp')}><Counter value={u.temperature} /> °C</Line>}
      <div className="mt-1 border-t border-line/[0.07] pt-1 empty:hidden">{ids.map((id) => <ServerLoad key={id} id={id} />)}</div>
      <Button variant="ghost" className="mt-3 w-full" onClick={() => { onClose(); setPage('diagnose') }}><Stethoscope size={14} strokeWidth={1.9} />{t('perf.open')}</Button>
    </div>
  )
}

/** Kapsel in der Titelleiste: zwei Ringe, in der großen Ansicht mit Zahlen. Ein Klick öffnet die Einzelheiten. */
export const PerfCapsule = memo(function PerfCapsule() {
  useRenderCount('PerfCapsule')
  const t = useT()
  const cpu = useStore((s) => s.usage?.cpu ?? null)
  // Auf das gerundet, was dasteht: Sonst zeichnet jede Messung neu, obwohl sich nichts Sichtbares ändert.
  const used = useStore((s) => (s.usage ? Math.round(s.usage.ramUsedMb / 102.4) * 102.4 : null))
  const total = useStore((s) => s.usage?.ramTotalMb ?? null)
  const [open, setOpen] = useState(false)
  const ref = useRef<HTMLButtonElement>(null)
  const close = useCallback(() => setOpen(false), [])
  if (cpu === null || used === null || !total) return null
  return (
    <>
      <button ref={ref} data-perf aria-haspopup="dialog" aria-expanded={open} aria-label={`${t('perf.title')}: CPU ${cpu} %, RAM ${num(used / 1024, 1)} GB`} onClick={() => setOpen((o) => !o)} className={clsx('press no-drag flex h-8 items-center gap-3 rounded-full px-2.5 text-[12.5px] font-medium text-dim large:px-3', open ? 'bg-line/[0.13]' : 'bg-line/[0.07] hover:bg-line/[0.11]')}>
        <span className="flex items-center gap-1.5"><Ring calm value={cpu} size={18} width={3} color={CPU} label="CPU" /><span className="hidden large:inline">CPU <span className="inline-block min-w-[3.1ch] text-right font-semibold tabular-nums text-fg">{cpu}</span> %</span></span>
        <span className="flex items-center gap-1.5"><Ring calm value={Math.round((used / total) * 100)} size={18} width={3} color={RAM} label="RAM" /><span className="hidden large:inline">RAM <span className="font-semibold tabular-nums text-fg">{num(used / 1024, 1)}</span> GB</span></span>
      </button>
      <Popover open={open} onClose={close} anchor={ref} label={t('perf.title')} width={284}><PerfDetails onClose={close} /></Popover>
    </>
  )
})
