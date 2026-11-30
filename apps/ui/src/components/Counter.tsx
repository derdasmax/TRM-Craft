import { animate, useReducedMotion } from 'framer-motion'
import { memo, useEffect, useRef } from 'react'

const fmt = (v: number, decimals: number) => v.toFixed(decimals).replace('.', ',')

/**
 * Zahl, die beim Ändern sanft zum neuen Wert zählt. Der Text wird direkt in einen festen Textknoten
 * geschrieben, nicht über React-State: Die Animation löst kein Neu-Rendern aus und legt keine DOM-Knoten neu an.
 */
export const Counter = memo(function Counter({ value, decimals = 0 }: { value: number; decimals?: number }) {
  const still = useReducedMotion()
  const host = useRef<HTMLSpanElement>(null)
  const node = useRef<Text | null>(null)
  const shown = useRef(value)
  useEffect(() => {
    const el = host.current
    if (!el) return
    if (!node.current) {
      node.current = document.createTextNode(fmt(shown.current, decimals))
      el.appendChild(node.current)
    }
    const text = node.current
    if (still || shown.current === value) { shown.current = value; text.nodeValue = fmt(value, decimals); return }
    const controls = animate(shown.current, value, {
      duration: 0.4,
      ease: [0.23, 1, 0.32, 1],
      onUpdate: (v) => { shown.current = v; text.nodeValue = fmt(v, decimals) },
    })
    return () => controls.stop()
  }, [value, decimals, still])
  return <span ref={host} />
})
