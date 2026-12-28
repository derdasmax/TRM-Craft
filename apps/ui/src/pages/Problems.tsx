import { Stethoscope } from 'lucide-react'
import clsx from 'clsx'
import { useEffect, useMemo, useState } from 'react'
import type { DoctorState, Problem } from '@trm/core'
import { AllClear, ProblemActions, ProblemDetails, SeverityIcon, serverName } from '../components/ProblemParts'
import { Button, PageHead, Segmented } from '../components/ui'
import { act } from '../lib/act'
import { invoke } from '../lib/bridge'
import { useStore } from '../lib/store'
import { dateTime } from '../lib/format'

function DoctorPanel({ d }: { d: DoctorState }) {
  const busy = d.phase === 'backup' || d.phase === 'testing'
  return (
    <div className="card mb-5 rounded-card p-4" data-doctor={d.phase}>
      <div className="mb-1 flex items-center gap-2 text-[15px] font-semibold"><Stethoscope size={16} className="text-accent" />Mod-Doktor · {serverName(d.serverId)}</div>
      <p className="text-[13px]">{d.message}</p>
      {d.suspects.length > 1 && <p className="mt-1 text-[12px] text-muted">Noch verdächtig: {d.suspects.length} Mods</p>}
      {busy && <div className="mt-3 h-1.5 overflow-hidden rounded-full bg-line/10"><div className="indeterminate h-full w-2/5 rounded-full bg-accent" /></div>}
      <div className="mt-3 flex gap-2">
        {busy && <Button variant="ghost" onClick={() => void act(() => invoke('problems.doctor', { serverId: d.serverId, action: 'cancel' }))}>Abbrechen</Button>}
        {(d.phase === 'done' && d.culprit) && <Button variant="ghost" onClick={() => void act(() => invoke('problems.doctor', { serverId: d.serverId, action: 'undo' }))}>Rückgängig</Button>}
      </div>
    </div>
  )
}

function Row({ p, onDetails }: { p: Problem; onDetails: () => void }) {
  return (
    <li className={clsx('card p-4', p.status !== 'open' && 'opacity-65')} data-problem={p.defId} data-status={p.status}>
      <div className="flex items-start gap-3">
        <SeverityIcon s={p.severity} />
        <div className="min-w-0 flex-1">
          <div className="flex flex-wrap items-baseline gap-x-2"><span className="text-[14.5px] font-semibold">{p.title}</span><span className="text-[12px] text-muted">{serverName(p.serverId)} · {dateTime(p.lastSeen)}{p.count > 1 ? ` · ${p.count}×` : ''}</span></div>
          <p className="mt-1 text-[13px] text-muted">{p.explain}</p>
          <div className="mt-3"><ProblemActions p={p} onDetails={onDetails} compact /></div>
        </div>
      </div>
    </li>
  )
}

/** Verlauf aller erkannten Fehler, pro Server, mit Status (offen / behoben / ignoriert). */
export function ProblemsPage() {
  const problems = useStore((s) => s.problems)
  const servers = useStore((s) => s.servers)
  const doctor = useStore((s) => s.doctor)
  const [scope, setScope] = useState<string>('all')
  const [show, setShow] = useState<'open' | 'all'>('open')
  const [details, setDetails] = useState<Problem | null>(null)
  const [db, setDb] = useState<{ version: string; count: number; source: string } | null>(null)
  const loadProblems = useStore((s) => s.loadProblems)
  useEffect(() => { void loadProblems(); void invoke('problems.db.info').then(setDb).catch(() => {}) }, [loadProblems])
  const all = useMemo(() => Object.values(problems).flat().sort((a, b) => Number(b.status === 'open') - Number(a.status === 'open') || b.lastSeen - a.lastSeen), [problems])
  const list = all.filter((p) => (scope === 'all' || p.serverId === scope) && (show === 'all' || p.status === 'open'))
  const openCount = all.filter((p) => p.status === 'open').length
  return (
    <div className="page-pad mx-auto max-w-[1080px]">
      <PageHead title="Probleme" sub={openCount === 0 ? 'Keine offenen Probleme.' : `${openCount} offen. Der Error-Assistent erkennt Fehler in Konsole, Logs und Crash-Reports.`}>
          <select value={scope} onChange={(e) => setScope(e.target.value)} className="field" aria-label="Server filtern">
            <option value="all">Alle Server</option>{Object.values(servers).map((s) => <option key={s.id} value={s.id}>{s.name}</option>)}<option value="_app">TRM-Craft (allgemein)</option>
          </select>
          <Segmented id="prob-show" value={show} onChange={setShow} options={[{ value: 'open', label: 'Offen' }, { value: 'all', label: 'Alle' }]} />
      </PageHead>
      {doctor && doctor.phase !== 'idle' && <DoctorPanel d={doctor} />}
      {list.length === 0 ? <AllClear /> : <ul className="space-y-3">{list.map((p) => <Row key={`${p.serverId}:${p.key}`} p={p} onDetails={() => setDetails(p)} />)}</ul>}
      <div className="mt-8 flex flex-wrap items-center gap-3 text-[12px] text-muted">
        {db && <span>Fehlerdatenbank {db.version} ({db.count} Fehler, {db.source})</span>}
        <Button variant="ghost" size="sm" className="!h-8" onClick={async () => { const r = await act(() => invoke('problems.db.update')); if (r) { setDb(r.info); useStore.getState().notify(r.updated ? `Fehlerdatenbank aktualisiert (${r.info.version}).` : 'Die Fehlerdatenbank ist aktuell.') } }}>Aktualisieren</Button>
      </div>
      {details && <ProblemDetails p={details} onClose={() => setDetails(null)} />}
    </div>
  )
}
