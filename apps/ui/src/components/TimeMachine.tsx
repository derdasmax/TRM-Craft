import { History, Trash2, ShieldCheck, Clock } from 'lucide-react'
import { useEscape } from '../lib/useEscape'
import { useState } from 'react'
import clsx from 'clsx'
import type { BackupInfo, ServerView } from '@trm/core'
import { Button } from './ui'
import { act } from '../lib/act'
import { invoke } from '../lib/bridge'
import { buildTimeline, relative } from '../lib/timeline'
import { useStore } from '../lib/store'

const size = (n: number) => (n > 1073741824 ? `${(n / 1073741824).toFixed(2)} GB` : `${(n / 1048576).toFixed(1)} MB`)
const delta = (n: number) => `${n >= 0 ? '+' : '−'}${size(Math.abs(n))}`

/** Zeitmaschine: Sicherungen als Zeitleiste. „Zurückreisen“ erstellt vorher automatisch eine Sicherung des jetzigen Stands. */
export function TimeMachine({ server, list, onChanged }: { server: ServerView; list: BackupInfo[]; onChanged: () => void }) {
  const notify = useStore((s) => s.notify)
  const [target, setTarget] = useState<BackupInfo | null>(null)
  const [busy, setBusy] = useState(false)
  const stopped = server.status === 'stopped' || server.status === 'crashed'
  const days = buildTimeline(list)
  useEscape(() => { if (!busy) setTarget(null) }, !!target)
  const go = async () => {
    if (!target) return
    setBusy(true)
    const ok = await act(async () => { await invoke('backups.restore', { id: server.id, file: target.file }); return true })
    setBusy(false); setTarget(null)
    if (ok) { notify('Zurückgereist. Dein vorheriger Stand liegt als „vor-wiederherstellung“ in der Zeitleiste.'); onChanged() }
  }
  return (
    <div data-timemachine>
      <ol className="relative ml-2 border-l border-line/[0.12] pl-6">
        {days.map((d) => (
          <li key={d.key} className="mb-6 last:mb-0">
            <h3 className="-ml-6 mb-3 flex items-center gap-2 text-[12px] font-semibold uppercase tracking-[0.1em] text-muted"><Clock size={13} strokeWidth={1.75} />{d.label}</h3>
            <ul className="space-y-2.5">
              {d.entries.map(({ b, delta: dl, kind }) => (
                <li key={b.file} data-backup={b.file} className="glass relative flex items-center gap-3 rounded-card px-4 py-3">
                  <span aria-hidden className={clsx('absolute -left-[31px] top-1/2 h-2.5 w-2.5 -translate-y-1/2 rounded-full ring-4 ring-bg', kind === 'sicherheit' ? 'bg-warn' : 'bg-accent')} />
                  <div className="min-w-0 flex-1">
                    <div className="flex flex-wrap items-center gap-2 text-[13.5px] font-medium">
                      {new Date(b.created).toLocaleTimeString('de-DE', { hour: '2-digit', minute: '2-digit' })} Uhr
                      <span className="text-[12px] font-normal text-muted">{relative(b.created)}</span>
                      {kind === 'sicherheit' && <span className="inline-flex items-center gap-1 rounded-full bg-warn/15 px-2 py-0.5 text-[11px] font-normal text-warn"><ShieldCheck size={11} />Sicherheits-Sicherung</span>}
                      {b.label && kind !== 'sicherheit' && <span className="rounded-full bg-raised px-2 py-0.5 text-[11px] font-normal text-muted">{b.label}</span>}
                    </div>
                    <div className="font-mono text-[12px] text-muted">{size(b.size)}{dl !== null && dl !== 0 && <span className="ml-2">{delta(dl)} zur vorherigen</span>}</div>
                  </div>
                  <Button variant="ghost" disabled={!stopped || busy} title={stopped ? 'Zu diesem Zeitpunkt zurückreisen' : 'Stoppe zuerst den Server'} data-travel onClick={() => setTarget(b)}><History size={14} />Zurückreisen</Button>
                  <button aria-label="Sicherung löschen" title="Sicherung löschen" onClick={async () => { await act(() => invoke('backups.delete', { id: server.id, file: b.file })); onChanged() }} className="no-drag grid h-8 w-8 place-items-center rounded-ctl text-muted hover:bg-danger/10 hover:text-danger"><Trash2 size={15} /></button>
                </li>
              ))}
            </ul>
          </li>
        ))}
      </ol>
      {target && (
        <div className="overlay-in fixed inset-0 z-40 grid place-items-center bg-bg/85 p-6" data-travel-dialog>
          <div role="dialog" aria-modal="true" aria-label="Zurückreisen" className="glass w-full max-w-md rounded-card p-6">
            <h2 className="font-display text-[19px] font-semibold">Zurück zum {new Date(target.created).toLocaleString('de-DE', { dateStyle: 'long', timeStyle: 'short' })}?</h2>
            <ul className="mt-3 space-y-2 text-[13px] text-muted">
              <li>• Welt und Dateien von „{server.name}“ gehen auf den Stand von damals zurück.</li>
              <li>• Alles, was seitdem passiert ist ({relative(target.created)}), wird rückgängig gemacht.</li>
              <li>• <span className="text-fg">Vorher wird automatisch eine Sicherung von jetzt erstellt</span> – du kannst jederzeit wieder vorreisen.</li>
            </ul>
            <div className="mt-6 flex justify-end gap-2">
              <Button variant="ghost" disabled={busy} onClick={() => setTarget(null)}>Abbrechen</Button>
              <Button disabled={busy} data-travel-confirm onClick={() => void go()}>{busy ? 'Reise läuft …' : 'Zurückreisen'}</Button>
            </div>
          </div>
        </div>
      )}
    </div>
  )
}
