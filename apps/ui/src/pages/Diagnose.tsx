import { Check, CircleAlert, CircleX, HardDrive, Loader2 } from 'lucide-react'
import clsx from 'clsx'
import { useEffect, useState } from 'react'
import type { DiagCheck, Problem } from '@trm/core'
import { Button } from '../components/ui'
import { invoke } from '../lib/bridge'
import { navigateFix } from '../lib/problemFix'
import { useStore } from '../lib/store'

const GROUPS: { id: DiagCheck['group']; label: string }[] = [{ id: 'system', label: 'System' }, { id: 'java', label: 'Java' }, { id: 'server', label: 'Server' }, { id: 'netzwerk', label: 'Netzwerk' }]
const Icon = ({ s }: { s: DiagCheck['status'] }) => s === 'ok' ? <Check size={17} strokeWidth={2.5} className="text-accent" aria-label="in Ordnung" /> : s === 'warn' ? <CircleAlert size={17} className="text-warn" aria-label="Warnung" /> : <CircleX size={17} className="text-danger" aria-label="Fehler" />

/** Prüft Java, Speicherplatz, RAM, Ports, playit, SFTP, Firewall und Internet per Klick: grüne und rote Haken. */
export function DiagnosePage() {
  const [checks, setChecks] = useState<DiagCheck[] | null>(null)
  const [error, setError] = useState<string | null>(null)
  const setPage = useStore((s) => s.setPage)
  const run = () => { setChecks(null); setError(null); invoke('diagnose.run').then(setChecks).catch((e: Error) => setError(e.message)) }
  useEffect(run, [])
  const bad = checks?.filter((c) => c.status === 'fail').length ?? 0
  const warn = checks?.filter((c) => c.status === 'warn').length ?? 0
  return (
    <div className="mx-auto max-w-3xl p-8">
      <div className="mb-5 flex flex-wrap items-end justify-between gap-3">
        <div><h1 className="font-display text-[24px] font-semibold tracking-tight">Diagnose</h1><p className="mt-1 text-[13px] text-muted" role="status" data-diag={checks ? (bad ? 'fail' : warn ? 'warn' : 'ok') : 'laden'}>{!checks ? 'Wird geprüft …' : bad ? `${bad} Problem${bad > 1 ? 'e' : ''} gefunden.` : warn ? `Fast alles in Ordnung, ${warn} Hinweis${warn > 1 ? 'e' : ''}.` : 'Alles in Ordnung.'}</p></div>
        <div className="flex gap-2"><Button variant="ghost" onClick={() => setPage('storage')}><HardDrive size={14} />Speicher</Button><Button onClick={run} disabled={!checks && !error}>{checks || error ? 'Erneut prüfen' : <><Loader2 size={14} className="animate-spin" />Prüft …</>}</Button></div>
      </div>
      {error && <div className="mb-4 rounded-card bg-danger/10 p-4 text-[13px]" role="alert" data-state="error">{error}<div className="mt-2"><Button variant="ghost" onClick={run}>Erneut versuchen</Button></div></div>}
      {!checks && !error && <div className="space-y-3" data-state="loading">{[0, 1, 2, 3].map((i) => <div key={i} className="skeleton h-14 rounded-card" />)}</div>}
      {checks && GROUPS.map((g) => {
        const list = checks.filter((c) => c.group === g.id)
        if (!list.length) return null
        return (
          <section key={g.id} className="mb-6"><h2 className="mb-2 font-display text-[12px] font-semibold uppercase tracking-[0.12em] text-muted">{g.label}</h2>
            <ul className="divide-y divide-line/[0.08] rounded-card bg-surface hairline">{list.map((c) => (
              <li key={c.id} className="flex items-center gap-3 px-4 py-3" data-check={c.id} data-status={c.status}>
                <Icon s={c.status} />
                <div className="min-w-0 flex-1"><div className="text-[13.5px] font-medium">{c.label}</div><div className={clsx('text-[12.5px]', c.status === 'ok' ? 'text-muted' : c.status === 'warn' ? 'text-warn' : 'text-danger')}>{c.detail}</div></div>
                {c.fix && c.status !== 'ok' && <Button variant="ghost" className="h-8 px-3 text-[12.5px]" onClick={() => navigateFix({ fix: c.fix, serverId: '_app' } as Problem)}>{c.fix.label}</Button>}
              </li>))}</ul></section>
        )
      })}
    </div>
  )
}
