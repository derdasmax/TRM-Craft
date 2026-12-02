import { useEffect } from 'react'

/** Esc schließt einen Dialog. `enabled = false` sperrt es (z. B. während etwas läuft). */
export function useEscape(onClose: () => void, enabled = true): void {
  useEffect(() => {
    if (!enabled) return
    const k = (e: KeyboardEvent) => { if (e.key === 'Escape' && !e.defaultPrevented) onClose() }
    window.addEventListener('keydown', k)
    return () => window.removeEventListener('keydown', k)
  }, [onClose, enabled])
}
