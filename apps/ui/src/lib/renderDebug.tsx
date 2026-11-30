import { useEffect, useRef, useState } from 'react'

/**
 * Debug-Schalter für unnötiges Neu-Rendern. Einschalten mit Strg+Umschalt+R (Anzeige unten links)
 * oder `localStorage.setItem('trm.debugRenders', '1')`. Ausgeschaltet kostet ein Aufruf nur eine Abfrage.
 */
const counts = new Map<string, number>()
let enabled = (() => { try { return localStorage.getItem('trm.debugRenders') === '1' } catch { return false } })()
const listeners = new Set<() => void>()

export const setRenderDebug = (on: boolean) => {
  enabled = on
  try { localStorage.setItem('trm.debugRenders', on ? '1' : '0') } catch { /* ignorieren */ }
  listeners.forEach((l) => l())
}
export const renderCounts = () => Object.fromEntries(counts)

/** In eine Komponente einbauen, die beobachtet werden soll: `useRenderCount('ServerCard')`. */
export function useRenderCount(name: string): void {
  if (enabled) counts.set(name, (counts.get(name) ?? 0) + 1)
}

/** Kleine Anzeige: Renders pro Sekunde je Komponente. Rote Werte (über 5/s) deuten auf ein Problem hin. */
export function RenderDebugOverlay() {
  const [on, setOn] = useState(enabled)
  const [rows, setRows] = useState<[string, number][]>([])
  const last = useRef(new Map<string, number>())
  useEffect(() => {
    const sync = () => setOn(enabled)
    listeners.add(sync)
    const key = (e: KeyboardEvent) => { if (e.ctrlKey && e.shiftKey && e.key.toLowerCase() === 'r') { e.preventDefault(); setRenderDebug(!enabled) } }
    window.addEventListener('keydown', key)
    return () => { listeners.delete(sync); window.removeEventListener('keydown', key) }
  }, [])
  useEffect(() => {
    if (!on) return
    const i = setInterval(() => {
      const next: [string, number][] = []
      for (const [k, v] of counts) next.push([k, v - (last.current.get(k) ?? 0)])
      last.current = new Map(counts)
      setRows(next.sort((a, b) => b[1] - a[1]))
    }, 1000)
    return () => clearInterval(i)
  }, [on])
  if (!on) return null
  return (
    <div className="pointer-events-none fixed bottom-2 left-2 z-[100] rounded-md bg-black/80 p-2 font-mono text-[10.5px] leading-tight text-white" aria-hidden>
      <div className="mb-1 opacity-60">Renders pro Sekunde</div>
      {rows.map(([k, v]) => <div key={k} className={v > 5 ? 'text-red-400' : ''}>{k}: {v}</div>)}
    </div>
  )
}
