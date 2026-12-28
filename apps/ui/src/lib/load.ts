import { useCallback, useEffect, useRef, useState } from 'react'

/** Wie lange ein lesender Aufruf höchstens dauern darf, bevor die Seite einen Fehlerzustand zeigt. */
export const LOAD_TIMEOUT_MS = 10_000

export class TimeoutError extends Error {
  constructor(what: string, ms: number) {
    super(`Zeitüberschreitung nach ${Math.round(ms / 1000)} Sekunden (${what}). Die App antwortet nicht.`)
    this.name = 'TimeoutError'
  }
}

/** Beendet ein Versprechen nach `ms` mit einer verständlichen Fehlermeldung, statt ewig zu warten. */
export function withTimeout<T>(p: Promise<T>, ms: number, what: string): Promise<T> {
  return new Promise<T>((resolve, reject) => {
    const timer = setTimeout(() => reject(new TimeoutError(what, ms)), ms)
    p.then((v) => { clearTimeout(timer); resolve(v) }, (e) => { clearTimeout(timer); reject(e) })
  })
}

export interface Loaded<T> {
  /** `loading`: erste Ladung läuft. `ready`: Daten da (auch leer). `error`: Laden fehlgeschlagen. */
  status: 'loading' | 'ready' | 'error'
  data: T | undefined
  error?: string
  /** Lädt neu, ohne dass die Liste zwischendurch verschwindet. */
  reload: () => void
}

/**
 * Lädt Daten für eine Seite. Jede Anfrage hat ein Zeitlimit, und eine veraltete Antwort (Seitenwechsel, andere Server-Auswahl)
 * wird verworfen und überschreibt nie eine neuere.
 */
export function useLoad<T>(fn: () => Promise<T>, deps: unknown[], what = 'Daten laden'): Loaded<T> {
  const [state, setState] = useState<{ status: Loaded<T>['status']; data: T | undefined; error?: string }>({ status: 'loading', data: undefined })
  const seq = useRef(0)
  const fnRef = useRef(fn)
  fnRef.current = fn
  const run = useCallback((initial: boolean) => {
    const id = ++seq.current
    if (initial) setState({ status: 'loading', data: undefined })
    withTimeout(Promise.resolve().then(() => fnRef.current()), LOAD_TIMEOUT_MS, what).then(
      (data) => { if (id === seq.current) setState({ status: 'ready', data }) },
      (e: unknown) => { if (id === seq.current) setState((s) => ({ status: 'error', data: s.data, error: e instanceof Error ? e.message : String(e) })) },
    )
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, deps)
  useEffect(() => { const latest = seq; run(true); return () => { latest.current++ } }, [run])
  const reload = useCallback(() => run(false), [run])
  const retry = useCallback(() => run(true), [run])
  return { ...state, reload: state.status === 'error' ? retry : reload }
}
