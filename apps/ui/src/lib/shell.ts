import { useEffect } from 'react'
import { useStore } from './store'

/** Ab dieser Fensterbreite (in Pixeln des Inhalts) hat die beschriftete Seitenleiste Platz. */
export const LARGE_FROM = 1180

export function shellFor(width: number, mode: 'auto' | 'large' | 'compact'): 'large' | 'compact' {
  return mode === 'auto' ? (width >= LARGE_FROM ? 'large' : 'compact') : mode
}

/** Hält große oder kompakte Ansicht passend zur Breite, auch bei Skalierung und Schriftgröße. */
export function useShell(): void {
  const mode = useStore((s) => s.settings.ui.sidebar)
  const zoom = useStore((s) => s.settings.ui.fontScale)
  useEffect(() => {
    const root = document.documentElement
    const apply = () => {
      const shell = shellFor(window.innerWidth / zoom, mode)
      root.dataset.shell = shell
      root.style.setProperty('--vh', `${window.innerHeight / zoom}px`)
      if (useStore.getState().shell !== shell) useStore.setState({ shell })
    }
    apply()
    if (typeof ResizeObserver === 'undefined') { window.addEventListener('resize', apply); return () => window.removeEventListener('resize', apply) }
    const ro = new ResizeObserver(apply)
    ro.observe(root)
    return () => ro.disconnect()
  }, [mode, zoom])
}

/** Strg+B oder Klick aufs Logo: wechselt zur anderen Ansicht. Passt sie ohnehin zur Breite, gilt wieder „automatisch“. */
export function toggleShell(): void {
  const { shell, settings, update } = useStore.getState()
  const next = shell === 'large' ? 'compact' : 'large'
  void update({ ui: { sidebar: shellFor(window.innerWidth / settings.ui.fontScale, 'auto') === next ? 'auto' : next } })
}
