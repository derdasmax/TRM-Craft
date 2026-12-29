import { useEffect, useRef } from 'react'

/** Offene Ebenen von unten nach oben. Esc schließt immer nur die oberste, nie mehrere auf einmal. */
const layers: { close: () => void }[] = []
let listening = false
function onKey(e: KeyboardEvent) {
  if (e.key !== 'Escape' || e.defaultPrevented) return
  const top = layers.at(-1)
  if (top) { e.preventDefault(); top.close() }
}

/** Esc schließt einen Dialog. `enabled = false`: Die Ebene ist gerade nicht offen. */
export function useEscape(onClose: () => void, enabled = true): void {
  const fn = useRef(onClose)
  fn.current = onClose
  useEffect(() => {
    if (!enabled) return
    if (!listening) { listening = true; window.addEventListener('keydown', onKey) }
    const layer = { close: () => fn.current() }
    layers.push(layer)
    return () => { const i = layers.indexOf(layer); if (i >= 0) layers.splice(i, 1) }
  }, [enabled])
}

/** Platzhalter, solange der Code eines Dialogs lädt: zeigt nichts, nimmt aber Esc schon an. */
export function EscapeWhileLoading({ onClose }: { onClose: () => void }): null {
  useEscape(onClose)
  return null
}
