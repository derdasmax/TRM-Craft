import { Loader2, ShieldCheck } from 'lucide-react'
import clsx from 'clsx'
import { useEffect, useState } from 'react'
import type { ModVerdict, SecurityRulesInfo } from '@trm/core'
import { ShieldBadge } from '../components/ShieldBadge'
import { Button, PageHead } from '../components/ui'
import { act } from '../lib/act'
import { askConfirm } from '../lib/ask'
import { invoke } from '../lib/bridge'
import { useStore } from '../lib/store'

/** Übersicht „Sicherheit“: Ampel für jede Mod und jedes Plugin, Quarantäne und Freigabe. */
export function SecurityPage() {
  const servers = Object.values(useStore((s) => s.servers)).sort((a, b) => a.createdAt.localeCompare(b.createdAt))
  const notify = useStore((s) => s.notify)
  const [id, setId] = useState<string>('')
  const [rows, setRows] = useState<ModVerdict[] | null>(null)
  const [scanning, setScanning] = useState(false)
  const [info, setInfo] = useState<SecurityRulesInfo | null>(null)
  const cur = id || servers[0]?.id || ''
  useEffect(() => { void invoke('security.rules').then(setInfo).catch(() => {}) }, [])
  // Beim schnellen Wechsel zählt nur die Antwort zum gerade gewählten Server.
  useEffect(() => { if (!cur) return; let old = false; setRows(null); invoke('security.list', { serverId: cur }).then((r) => { if (!old) setRows(r) }).catch(() => { if (!old) setRows([]) }); return () => { old = true } }, [cur])
  const scan = async () => { setScanning(true); const r = await act(() => invoke('security.scan', { serverId: cur })); setScanning(false); if (r) { setRows(r); const red = r.filter((x) => x.verdict === 'red').length; notify(red ? `${red} gefährliche Datei${red > 1 ? 'en' : ''} gefunden.` : `${r.length} Dateien geprüft: nichts Gefährliches gefunden.`) } }
  const count = (k: ModVerdict['verdict']) => rows?.filter((r) => r.verdict === k).length ?? 0
  return (
    <div className="page-pad mx-auto max-w-[1080px]">
      <PageHead title="Sicherheit" sub="Prüft jede Mod und jedes Plugin: Woher kommt die Datei, und steckt etwas Verdächtiges drin?">
          <select value={cur} onChange={(e) => setId(e.target.value)} className="field" aria-label="Server">{servers.map((s) => <option key={s.id} value={s.id}>{s.name}</option>)}</select>
          <Button onClick={() => void scan()} disabled={!cur || scanning}>{scanning ? <><Loader2 size={14} className="animate-spin" />Prüft …</> : <><ShieldCheck size={14} />Alle prüfen</>}</Button>
      </PageHead>
      <p className="mb-5 rounded-card bg-raised/50 px-4 py-3 text-[12.5px] text-muted" data-security="hint">Der Check ist eine Hilfe, keine Garantie: Er erkennt bekannte Muster und die Herkunft bei Modrinth und CurseForge. Neue, unbekannte Schadsoftware kann durchrutschen. Lade Mods nur aus vertrauenswürdigen Quellen.</p>
      {servers.length === 0 && <div className="empty px-6 py-12 text-center text-[13px] text-muted" data-empty="security">Noch kein Server. Lege einen an, dann erscheinen hier seine Mods und Plugins.</div>}
      {cur && rows === null && <div className="space-y-3" data-state="loading">{[0, 1, 2].map((i) => <div key={i} className="skeleton h-14 rounded-card" />)}</div>}
      {rows && rows.length === 0 && <div className="empty px-6 py-12 text-center text-[13px] text-muted" data-empty="security">Noch nichts geprüft oder keine Mods/Plugins vorhanden. Klicke auf „Alle prüfen“.</div>}
      {rows && rows.length > 0 && (
        <>
          <div className="mb-3 flex gap-4 text-[12.5px]">{(['green', 'yellow', 'red'] as const).map((k) => <span key={k} className="flex items-center gap-1.5"><ShieldBadge v={{ verdict: k } as ModVerdict} size={14} />{count(k)} {k === 'green' ? 'unauffällig' : k === 'yellow' ? 'unbekannt' : 'verdächtig'}</span>)}</div>
          <ul className="divide-y divide-line/[0.06] card">{rows.map((v) => (
            <li key={`${v.file}${v.sha1}`} className="flex items-start gap-3 px-4 py-3" data-verdict={v.verdict} data-quarantined={v.quarantined ? '1' : undefined}>
              <div className="mt-0.5"><ShieldBadge v={v} size={18} /></div>
              <div className="min-w-0 flex-1"><div className="flex flex-wrap items-baseline gap-2"><span className="truncate font-mono text-[13px]">{v.file}</span>{v.quarantined && <span className="rounded-full bg-[rgb(var(--danger-fill)/0.14)] px-2 py-0.5 text-[11px] text-danger">Quarantäne</span>}{v.origin.kind !== 'unbekannt' && <span className="rounded-full bg-raised px-2 py-0.5 text-[11px] text-muted">{v.origin.kind === 'modrinth' ? 'Modrinth' : 'CurseForge'}</span>}</div>
                <p className={clsx('mt-0.5 text-[12.5px]', v.verdict === 'red' ? 'text-danger' : v.verdict === 'yellow' ? 'text-warn' : 'text-muted')}>{v.summary}</p>
                {v.findings.length > 0 && <ul className="mt-1 list-disc space-y-0.5 pl-5 text-[12px] text-muted">{v.findings.map((f) => <li key={f.id}>{f.title}</li>)}</ul>}</div>
              {v.quarantined && <Button variant="ghost" size="sm" className="!h-8" onClick={async () => { if (!(await askConfirm(`„${v.file}“ ausdrücklich freigeben? Die Datei wurde als gefährlich eingestuft. Gib sie nur frei, wenn du sicher bist, dass sie harmlos ist.`, { confirm: 'Freigeben', danger: true }))) return; await act(() => invoke('security.release', { serverId: cur, file: v.file })); const r = await act(() => invoke('security.list', { serverId: cur })); if (r) setRows(r) }}>Freigeben</Button>}
            </li>))}</ul>
        </>
      )}
      <div className="mt-8 flex flex-wrap items-center gap-3 text-[12px] text-muted">{info && <span>Regeln {info.version} ({info.count} Regeln, {info.source})</span>}<Button variant="ghost" size="sm" className="!h-8" onClick={async () => { const r = await act(() => invoke('security.rules.update')); if (r) { setInfo(r.info); notify(r.updated ? `Sicherheitsregeln aktualisiert (${r.info.version}).` : 'Die Sicherheitsregeln sind aktuell.') } }}>Regeln aktualisieren</Button></div>
    </div>
  )
}
