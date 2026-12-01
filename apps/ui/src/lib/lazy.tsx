import { lazy, type ComponentType } from 'react'

/** Lädt ein Modul höchstens dreimal. Erst dann gilt der Fehler (die Fehlerseite bietet „Erneut versuchen“ an). */
async function loadWithRetry<T>(load: () => Promise<T>): Promise<T> {
  let last: unknown
  for (let i = 0; i < 3; i++) {
    try { return await load() } catch (e) { last = e; await new Promise((r) => setTimeout(r, 250 * (i + 1))) }
  }
  throw last
}

const retryHooks = new Set<() => void>()
/** Wird von „Erneut versuchen“ aufgerufen: Ein fehlgeschlagener Ladeversuch bleibt in React.lazy sonst für immer gespeichert. */
export function resetLazyComponents() { retryHooks.forEach((r) => r()) }

export interface LazyHolder<C> { current: C }

/**
 * React.lazy mit Wiederholung für Teile, die bewusst nachgeladen werden (z. B. der große Code-Editor). Anzeige über `<LazyHost of={…} />`.
 * Seiten und Reiter sind absichtlich NICHT lazy: In einer Desktop-App liegt alles lokal, und ein fehlender Teil darf nie eine Seite leeren.
 */
// eslint-disable-next-line @typescript-eslint/no-explicit-any
export function lazyRetry<C extends ComponentType<any>>(load: () => Promise<{ default: C }>): LazyHolder<ComponentType<any>> {
  const holder: LazyHolder<ComponentType<any>> = { current: lazy(() => loadWithRetry(load)) }
  retryHooks.add(() => { holder.current = lazy(() => loadWithRetry(load)) })
  return holder
}

/** Zeigt eine mit `lazyRetry` angelegte Komponente. Nach „Erneut versuchen“ nimmt sie die neu angelegte lazy-Komponente. */
// eslint-disable-next-line @typescript-eslint/no-explicit-any
export function LazyHost({ of, ...props }: { of: LazyHolder<ComponentType<any>> } & Record<string, unknown>) {
  const C = of.current
  return <C {...props} />
}
