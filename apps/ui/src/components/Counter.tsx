import { num } from '../lib/format'
import { memo, useEffect, useRef } from 'react'
import { Spring } from '../lib/spring'

const fmt = num

/**
 * Zahl, die beim Ändern sanft zum neuen Wert zählt. Der Text wird direkt in einen festen Textknoten
 * geschrieben, nicht über React-State: Die Animation löst kein Neu-Rendern aus und legt keine DOM-Knoten neu an.
 */
export const Counter = memo(function Counter({ value, decimals = 0 }: { value: number; decimals?: number }) {
  const host = useRef<HTMLSpanElement>(null)
  const spring = useRef<Spring | null>(null)
  const digits = useRef(decimals)
  digits.current = decimals
  const start = useRef(value)
  useEffect(() => {
    const el = host.current
    if (!el) return
    const text = document.createTextNode(fmt(start.current, digits.current))
    el.replaceChildren(text)
    // Nur schreiben, wenn sich die sichtbare Zahl ändert.
    const s = new Spring(start.current, (v) => { const f = fmt(v, digits.current); if (text.nodeValue !== f) text.nodeValue = f }, { response: 0.45, precision: 0.02 })
    spring.current = s
    return () => { s.stop(); start.current = s.target }
  }, [])
  useEffect(() => {
    const s = spring.current
    if (!s) return
    // Im verdeckten Fenster läuft kein Bild: direkt setzen.
    if (document.hidden) s.jump(value); else s.to(value)
  }, [value, decimals])
  return <span ref={host} />
})
