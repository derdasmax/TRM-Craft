import { animate, useReducedMotion } from 'framer-motion'
import { useEffect, useRef, useState } from 'react'

/** Zahl, die beim Ändern sanft zum neuen Wert zählt. */
export function Counter({ value, decimals = 0 }: { value: number; decimals?: number }) {
  const still = useReducedMotion()
  const [shown, setShown] = useState(value)
  const from = useRef(value)
  useEffect(() => {
    if (still || from.current === value) { from.current = value; return }
    const controls = animate(from.current, value, { duration: 0.5, ease: [0.23, 1, 0.32, 1], onUpdate: (v) => setShown(v), onComplete: () => { from.current = value } })
    from.current = value
    return () => controls.stop()
  }, [value, still])
  return <>{(still ? value : shown).toFixed(decimals).replace('.', ',')}</>
}
