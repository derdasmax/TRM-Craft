import { Component, type ReactNode } from 'react'

interface Props {
  children: ReactNode
  /** `page`: Meldung innerhalb der Seite mit „Erneut versuchen“. `overlay`: Vollbild-Meldung (Dialoge). */
  variant?: 'page' | 'overlay'
  onClose?: () => void
  /** Ändert sich dieser Wert (z. B. Seitenwechsel), wird der Fehler zurückgesetzt. */
  resetKey?: string
}

/** Fängt Darstellungsfehler ab und zeigt sie an. Nie ein stiller Rückfall auf das Dashboard und nie eine leere Fläche. */
export class ErrorBoundary extends Component<Props, { error: Error | null }> {
  state = { error: null as Error | null }
  static getDerivedStateFromError(error: Error) { return { error } }
  componentDidCatch(error: Error) { console.error('UI-Fehler:', error) }
  componentDidUpdate(prev: Props) { if (this.state.error && prev.resetKey !== this.props.resetKey) this.setState({ error: null }) }
  render() {
    const { error } = this.state
    if (!error) return this.props.children
    const body = (
      <div className="glass w-full max-w-lg rounded-card p-6" role="alert">
        <h2 className="font-display text-[17px] font-semibold">Hier ist ein Fehler aufgetreten</h2>
        <p className="mt-1 text-[13px] text-muted">Der Rest der App funktioniert weiter.</p>
        <pre className="mt-3 max-h-48 select-text overflow-auto whitespace-pre-wrap rounded-ctl bg-raised/60 p-3 font-mono text-[12px] text-danger">{error.message}{error.stack ? `\n\n${error.stack.split('\n').slice(0, 4).join('\n')}` : ''}</pre>
        <div className="mt-4 flex gap-2">
          <button className="no-drag rounded-ctl bg-accent px-4 py-2 text-[13px] font-medium text-accent-fg" onClick={() => this.setState({ error: null })}>Erneut versuchen</button>
          {this.props.onClose && <button className="no-drag hairline rounded-ctl bg-raised/60 px-4 py-2 text-[13px]" onClick={() => { this.setState({ error: null }); this.props.onClose?.() }}>Schließen</button>}
        </div>
      </div>
    )
    return this.props.variant === 'page' ? <div className="grid place-items-center p-10">{body}</div> : <div className="fixed inset-0 z-50 grid place-items-center bg-bg/80 p-6">{body}</div>
  }
}
