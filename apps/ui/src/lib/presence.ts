import { useEffect, useState } from 'react'

/**
 * Hält etwas beim Schließen noch kurz sichtbar, damit es ausblenden kann. Bewusst mit fester Zeit statt auf ein Animationsende
 * zu warten: Kommt das nie an, bliebe sonst eine unsichtbare Fläche liegen, die alle Klicks schluckt.
 */
export function usePresence(open: boolean, ms = 130): { mounted: boolean; closing: boolean } {
  const [mounted, setMounted] = useState(open)
  if (open && !mounted) setMounted(true)
  useEffect(() => {
    if (open || !mounted) return
    const t = setTimeout(() => setMounted(false), ms)
    return () => clearTimeout(t)
  }, [open, mounted, ms])
  return { mounted: open || mounted, closing: !open && mounted }
}
