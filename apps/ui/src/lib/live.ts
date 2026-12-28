import { useEffect, useState } from 'react'
import type { AppEvents, EventName } from '@trm/core'
import { onEvent } from './bridge'
import { useLoad, type Loaded } from './load'

/** Lädt einen Stand und hält ihn mit einem Ereignis aktuell. `pick` wählt aus dem Ereignis den neuen Stand (oder nichts). */
export function useLive<T, E extends EventName>(fn: () => Promise<T>, deps: unknown[], event: E, pick: (p: AppEvents[E], old: T | undefined) => T | undefined, what?: string): Loaded<T> & { set: (v: T) => void } {
  const q = useLoad(fn, deps, what)
  const [live, setLive] = useState<{ from: T | undefined; v: T } | null>(null)
  const data = live && live.from === q.data ? live.v : q.data
  useEffect(() => onEvent(event, (p) => { const v = pick(p, data); if (v !== undefined) setLive({ from: q.data, v }) }), [event, pick, data, q.data])
  return { ...q, data, set: (v) => setLive({ from: q.data, v }) }
}
