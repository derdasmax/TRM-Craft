import { CheckCircle2, Info, TriangleAlert } from 'lucide-react'
import { useEffect, useState } from 'react'
import clsx from 'clsx'
import { adviseServer, type Advice, type ServerView, type StatsSample } from '@trm/core'
import { Button } from './ui'
import { act } from '../lib/act'
import { invoke } from '../lib/bridge'
import { useStore } from '../lib/store'

/** Leistungs-Assistent: konkrete Empfehlungen aus den Messwerten, jede mit einem Knopf zum Anwenden. */
export function PerfAdvisor({ server, samples }: { server: ServerView; samples: StatsSample[] }) {
  const notify = useStore((s) => s.notify)
  const [props, setProps] = useState<Record<string, string>>({})
  const [sysMb, setSysMb] = useState(16384)
  const [done, setDone] = useState<string[]>([])
  useEffect(() => { invoke('servers.properties.get', server.id).then(setProps).catch(() => {}); invoke('system.memory').then((m) => setSysMb(m.totalMb)).catch(() => {}) }, [server.id])
  const advice = adviseServer({ ramMb: server.ramMb, jvmPreset: server.jvmPreset, samples, props, systemMb: sysMb, running: server.status === 'running' }).filter((a) => !done.includes(a.id))
  const apply = async (a: Advice) => {
    const p = a.apply; if (!p) return
    const ok = await act(async () => {
      if (p.kind === 'ram') await invoke('servers.update', { id: server.id, patch: { ramMb: p.ramMb } })
      else if (p.kind === 'preset') await invoke('servers.update', { id: server.id, patch: { jvmPreset: p.jvmPreset } })
      else { await invoke('servers.properties.set', { id: server.id, values: p.values }); setProps((x) => ({ ...x, ...p.values })) }
      return true
    })
    if (ok) { setDone((d) => [...d, a.id]); notify(server.status === 'running' ? 'Übernommen. Gilt nach dem nächsten Neustart des Servers.' : 'Übernommen.') }
  }
  const iconFor = (l: Advice['level']) => (l === 'good' ? CheckCircle2 : l === 'warn' ? TriangleAlert : Info)
  return (
    <section data-perf-advisor className="glass rounded-card p-5">
      <h3 className="mb-3 text-[14px] font-medium">Leistungs-Assistent</h3>
      <ul className="space-y-3">
        {advice.map((a) => {
          const I = iconFor(a.level)
          return (
            <li key={a.id} data-advice={a.id} className="flex items-start gap-3">
              <I size={17} strokeWidth={1.75} className={clsx('mt-0.5 shrink-0', a.level === 'good' ? 'text-accent' : a.level === 'warn' ? 'text-warn' : 'text-muted')} />
              <div className="min-w-0 flex-1"><div className="text-[13.5px] font-medium">{a.title}</div><p className="text-[12.5px] text-muted">{a.why}</p></div>
              {a.apply && <Button variant="ghost" onClick={() => void apply(a)}>{a.applyLabel}</Button>}
            </li>
          )
        })}
        {advice.length === 0 && <li className="text-[13px] text-muted">Alle Empfehlungen wurden übernommen.</li>}
      </ul>
    </section>
  )
}
