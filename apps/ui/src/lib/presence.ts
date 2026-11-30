import { useIsPresent, type MotionStyle } from 'framer-motion'

/**
 * Für Vollbild-Overlays unter `AnimatePresence`: Solange sie ausgeblendet werden (oder falls die Ausblendung hängen bleibt),
 * nehmen sie keine Klicks mehr an. So kann ein unsichtbares Overlay nie die Oberfläche blockieren.
 */
export function usePresenceGuard(): MotionStyle {
  const present = useIsPresent()
  return present ? {} : { pointerEvents: 'none' }
}
