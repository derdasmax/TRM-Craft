import { useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react'
import { motionOff, Spring } from './spring'
import { rectScale } from './zoom'

/** Gespeicherte Reihenfolge auf die vorhandenen Kacheln anwenden: Unbekanntes fällt weg, Neues kommt an seinen Standardplatz. */
export function tileOrder(saved: string[], known: string[]): string[] {
  const out = saved.filter((id, i) => known.includes(id) && saved.indexOf(id) === i)
  known.forEach((id, i) => {
    if (out.includes(id)) return
    const before = known.slice(0, i).reverse().find((k) => out.includes(k))
    out.splice(before ? out.indexOf(before) + 1 : 0, 0, id)
  })
  return out
}
export function moveTile(order: string[], id: string, to: number): string[] {
  const rest = order.filter((x) => x !== id)
  rest.splice(Math.max(0, Math.min(rest.length, to)), 0, id)
  return rest
}

interface Tile { x: Spring; y: Spring; dx: number; dy: number }
const HYSTERESIS = 10

/**
 * Kacheln mit dem Zeiger umsortieren. Die gezogene Kachel klebt 1:1 am Zeiger (dort, wo man sie gegriffen hat), die anderen
 * machen per Feder Platz. Beim Loslassen übernimmt die Feder das Tempo des Zeigers.
 */
export function useTiles(order: string[], onChange: (order: string[]) => void) {
  const host = useRef<HTMLDivElement>(null)
  const tiles = useRef(new Map<string, Tile>())
  const [dragging, setDragging] = useState<string | null>(null)
  const latest = useRef({ order, onChange })
  latest.current = { order, onChange }
  const [live, setLive] = useState<string[] | null>(null)
  const shown = live ?? order
  const before = useRef<Map<string, { x: number; y: number }> | null>(null)
  const drag = useRef<{ id: string; grabX: number; grabY: number; px: number; py: number; vx: number; vy: number; t: number; k: number; over: string | null } | null>(null)

  const el = (id: string) => host.current?.querySelector<HTMLElement>(`[data-tile="${id}"]`) ?? null
  const paint = (id: string) => {
    const t = tiles.current.get(id), e = el(id)
    if (!t || !e) return
    e.style.transform = t.dx || t.dy || drag.current?.id === id ? `translate3d(${t.dx}px, ${t.dy}px, 0)${drag.current?.id === id ? ' scale(1.02)' : ''}` : ''
  }
  const tile = (id: string): Tile => {
    let t = tiles.current.get(id)
    if (!t) {
      const n: Tile = { dx: 0, dy: 0, x: new Spring(0, (v) => { n.dx = v; paint(id) }, { response: 0.36 }), y: new Spring(0, (v) => { n.dy = v; paint(id) }, { response: 0.36 }) }
      tiles.current.set(id, (t = n))
    }
    return t
  }
  /** Merkt sich, wo alles gerade zu sehen ist (nicht, wo es hingehört): Von dort startet die Bewegung. */
  const remember = () => {
    before.current = new Map(latest.current.order.map((id) => { const e = el(id), t = tiles.current.get(id); return [id, { x: (e?.offsetLeft ?? 0) + (t?.dx ?? 0), y: (e?.offsetTop ?? 0) + (t?.dy ?? 0) }] }))
  }
  const follow = () => {
    const d = drag.current, e = d && el(d.id), box = host.current
    if (!d || !e || !box) return
    const r = box.getBoundingClientRect(), t = tile(d.id)
    t.x.stop(); t.y.stop()
    t.dx = d.px - r.left / d.k - d.grabX - e.offsetLeft
    t.dy = d.py - r.top / d.k - d.grabY - e.offsetTop
    t.x.value = t.dx; t.y.value = t.dy
    paint(d.id)
  }

  useLayoutEffect(() => {
    const from = before.current
    before.current = null
    if (!from) return
    for (const [id, at] of from) {
      if (drag.current?.id === id) { follow(); continue }
      const e = el(id)
      if (!e) continue
      const [dx, dy] = [at.x - e.offsetLeft, at.y - e.offsetTop]
      if (!dx && !dy) continue
      const t = tile(id)
      if (motionOff()) { t.x.jump(0); t.y.jump(0); continue }
      const [vx, vy] = [t.x.velocity, t.y.velocity]
      t.dx = t.x.value = dx; t.dy = t.y.value = dy
      paint(id)
      t.x.to(0, vx); t.y.to(0, vy)
    }
  })

  // `remember` liest nur Refs und ändert sich deshalb nie sinnvoll.
  const reorder = useCallback((next: string[], final: boolean) => {
    remember()
    if (final) { setLive(null); latest.current.onChange(next) } else setLive(next)
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [])

  const cleanup = useRef<(() => void) | null>(null)
  useEffect(() => () => { cleanup.current?.(); tiles.current.forEach((t) => { t.x.stop(); t.y.stop() }) }, [])

  const onPointerDown = useCallback((id: string) => (e: React.PointerEvent<HTMLElement>) => {
    if (e.button !== 0 || drag.current) return
    const target = e.target as HTMLElement
    if (!target.closest('[data-tile-grip]') && target.closest('button, a, input, select, textarea, [role="radiogroup"], [data-nodrag]')) return
    const node = e.currentTarget, box = host.current
    if (!box) return
    const k = rectScale(), r = node.getBoundingClientRect()
    const [sx, sy, pid] = [e.clientX, e.clientY, e.pointerId]
    const start = { grabX: (sx - r.left) / k, grabY: (sy - r.top) / k }
    let current = latest.current.order
    const move = (ev: PointerEvent) => {
      if (ev.pointerId !== pid) return
      if (!drag.current) {
        if (Math.hypot(ev.clientX - sx, ev.clientY - sy) < HYSTERESIS) return
        try { node.setPointerCapture(pid) } catch { /* Zeiger schon weg */ }
        drag.current = { id, ...start, px: sx / k, py: sy / k, vx: 0, vy: 0, t: ev.timeStamp, k, over: null }
        setDragging(id)
      }
      const d = drag.current
      const [px, py] = [ev.clientX / k, ev.clientY / k]
      const dt = (ev.timeStamp - d.t) / 1000
      if (dt > 0) { d.vx = 0.7 * ((px - d.px) / dt) + 0.3 * d.vx; d.vy = 0.7 * ((py - d.py) / dt) + 0.3 * d.vy }
      d.px = px; d.py = py; d.t = ev.timeStamp
      follow()
      // Über welcher Kachel steht der Zeiger? Es zählt ihr Platz im Raster, nicht wo sie gerade hinschwebt.
      const b = box.getBoundingClientRect(), [lx, ly] = [px - b.left / k, py - b.top / k]
      const hit = current.find((o) => { const n = o === id ? null : el(o); return n && lx >= n.offsetLeft && lx <= n.offsetLeft + n.offsetWidth && ly >= n.offsetTop && ly <= n.offsetTop + n.offsetHeight }) ?? null
      if (hit && hit !== d.over) { current = moveTile(current, id, current.indexOf(hit)); reorder(current, false) }
      d.over = hit
    }
    const end = (ev?: PointerEvent) => {
      if (ev && ev.pointerId !== pid) return
      cleanup.current?.(); cleanup.current = null
      const d = drag.current
      if (!d) return
      drag.current = null
      setDragging(null)
      const t = tile(id)
      const still = !ev || ev.timeStamp - d.t > 80
      t.x.to(0, still ? 0 : d.vx); t.y.to(0, still ? 0 : d.vy)
      if (current !== latest.current.order) reorder(current, true)
    }
    window.addEventListener('pointermove', move)
    window.addEventListener('pointerup', end)
    window.addEventListener('pointercancel', end)
    cleanup.current = () => { window.removeEventListener('pointermove', move); window.removeEventListener('pointerup', end); window.removeEventListener('pointercancel', end) }
  // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [reorder])

  /** Ohne Maus: Pfeiltasten am Griff schieben die Kachel einen Platz weiter. */
  const onKeyDown = useCallback((id: string) => (e: React.KeyboardEvent) => {
    const step = e.key === 'ArrowLeft' || e.key === 'ArrowUp' ? -1 : e.key === 'ArrowRight' || e.key === 'ArrowDown' ? 1 : 0
    if (!step) return
    e.preventDefault()
    const o = latest.current.order
    const next = moveTile(o, id, o.indexOf(id) + step)
    if (next.join() !== o.join()) reorder(next, true)
  }, [reorder])

  return { host, order: shown, dragging, onPointerDown, onKeyDown }
}
