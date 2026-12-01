import { Component, type ReactNode } from 'react'
import { copyDetails } from './LoadState'
import { resetLazyComponents } from '../lib/lazy'
import { invoke } from '../lib/bridge'

interface Props {
  children: ReactNode
  /** `page`: Meldung innerhalb der Seite mit „Erneut versuchen“. `overlay`: Vollbild-Meldung (Dialoge). */
  variant?: 'page' | 'overlay' | 'inline'
  /** Für `inline`: schlichter Ersatz (z. B. leere Titelleiste), damit der Rest bedienbar bleibt. */
  fallback?: ReactNode
  onClose?: () => void
  /** Ändert sich dieser Wert (z. B. Seitenwechsel), wird der Fehler zurückgesetzt. */
  resetKey?: string
}

/** Fängt Darstellungsfehler ab und zeigt sie an. Nie ein stiller Rückfall auf das Dashboard und nie eine leere Fläche. */
export class ErrorBoundary extends Component<Props, { error: Error | null }> {
  state = { error: null as Error | null }
  static getDerivedStateFromError(error: Error) { return { error } }
  componentDidCatch(error: Error, info: { componentStack?: string | null }) {
    console.error('UI-Fehler:', error)
    // Auch ins Protokoll (renderer.log), damit sich ein Fehler später nachvollziehen lässt.
    void invoke('app.log', { level: 'error', msg: `Fehlergrenze (${this.props.resetKey ?? 'App'}): ${error.message}\n${(error.stack ?? '').split('\n').slice(0, 6).join('\n')}\n${(info.componentStack ?? '').split('\n').slice(0, 6).join('\n')}` }).catch(() => {})
  }
  componentDidUpdate(prev: Props) { if (this.state.error && prev.resetKey !== this.props.resetKey) this.setState({ error: null }) }
  render() {
    const { error } = this.state
    if (!error) return this.props.children
    if (this.props.variant === 'inline') return this.props.fallback ?? null
    const body = (
      <div className="glass w-full max-w-lg rounded-card p-6" role="alert">
        <h2 className="font-display text-[17px] font-semibold">Hier ist ein Fehler aufgetreten</h2>
        <p className="mt-1 text-[13px] text-muted">Der Rest der App funktioniert weiter. Menü und Titelleiste bleiben bedienbar.</p>
        <pre className="mt-3 max-h-48 select-text overflow-auto whitespace-pre-wrap rounded-ctl bg-raised/60 p-3 font-mono text-[12px] text-danger">{error.message}{error.stack ? `\n\n${error.stack.split('\n').slice(0, 4).join('\n')}` : ''}</pre>
        <div className="mt-4 flex gap-2">
          <button className="no-drag rounded-ctl bg-accent px-4 py-2 text-[13px] font-medium text-accent-fg" onClick={() => { resetLazyComponents(); this.setState({ error: null }) }}>Erneut versuchen</button>
          <button className="no-drag hairline rounded-ctl bg-raised/60 px-4 py-2 text-[13px]" onClick={() => void copyDetails(`${error.message}\n${error.stack ?? ''}`)}>Details kopieren</button>
          {this.props.onClose && <button className="no-drag hairline rounded-ctl bg-raised/60 px-4 py-2 text-[13px]" onClick={() => { this.setState({ error: null }); this.props.onClose?.() }}>Schließen</button>}
        </div>
      </div>
    )
    return this.props.variant === 'page' ? <div className="grid place-items-center p-10">{body}</div> : <div className="fixed inset-0 z-50 grid place-items-center bg-bg/80 p-6">{body}</div>
  }
}
