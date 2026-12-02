import { TriangleAlert } from 'lucide-react'
import { copyText } from '../lib/clipboard'
import { useStore } from '../lib/store'
import type { Loaded } from '../lib/load'

/** Kopiert Fehlerdetails in die Zwischenablage (für den Chat oder einen Fehlerbericht). */
export async function copyDetails(text: string) {
  try {
    await copyText(text)
    useStore.getState().notify('Details kopiert.')
  } catch {
    useStore.getState().notify('Kopieren nicht möglich. Details stehen in der Protokolldatei (Einstellungen → Protokolle öffnen).')
  }
}

/** Ladezustand im Design der App: ruhige Platzhalterzeilen, rein per CSS animiert (hängt nie an JavaScript). */
export function Skeleton({ rows = 4 }: { rows?: number }) {
  return (
    <div className="space-y-3" role="status" aria-label="Wird geladen" data-state="loading">
      {Array.from({ length: rows }, (_, i) => <div key={i} className="skeleton h-12 rounded-card" style={{ opacity: 1 - i * 0.15 }} />)}
    </div>
  )
}

/** Fehlerzustand: verständliche Meldung, „Erneut versuchen“ und „Details kopieren“. */
export function ErrorState({ title = 'Das konnte nicht geladen werden', message, details, onRetry }: { title?: string; message: string; details?: string; onRetry?: () => void }) {
  return (
    <div className="glass mx-auto flex max-w-xl gap-3 rounded-card p-5" role="alert" data-state="error">
      <TriangleAlert size={20} className="mt-0.5 shrink-0 text-danger" strokeWidth={1.75} />
      <div className="min-w-0 flex-1">
        <h3 className="font-display text-[15px] font-semibold">{title}</h3>
        <p className="mt-1 break-words text-[13px] text-muted">{message}</p>
        <div className="mt-3 flex flex-wrap gap-2">
          {onRetry && <button className="no-drag rounded-ctl bg-accent px-4 py-2 text-[13px] font-medium text-accent-fg" onClick={onRetry}>Erneut versuchen</button>}
          <button className="no-drag hairline rounded-ctl bg-raised/60 px-4 py-2 text-[13px]" onClick={() => void copyDetails(`${title}\n${message}${details ? `\n\n${details}` : ''}\nTRM-Craft ${useStore.getState().info?.version ?? ''}`)}>Details kopieren</button>
        </div>
      </div>
    </div>
  )
}

/** Für Listen und Reiter: zeigt Laden oder Fehler, solange die Daten nicht bereit sind. */
export function LoadState({ q }: { q: Loaded<unknown> }) {
  return q.status === 'error' ? <ErrorState message={q.error ?? 'Unbekannter Fehler'} onRetry={q.reload} /> : <Skeleton />
}
