import { create } from 'zustand'
import { useEffect } from 'react'
import { invoke } from './bridge'

/** Eigene Bilder der Server, einmal geladen und überall gleich (Kopf der Serverseite, Einstellungen). */
const useIcons = create<{ icons: Record<string, string | null> }>(() => ({ icons: {} }))
export const setServerIcon = (id: string, src: string | null) => useIcons.setState((s) => ({ icons: { ...s.icons, [id]: src } }))
export function useServerIcon(id: string): string | null {
  const icon = useIcons((s) => s.icons[id])
  useEffect(() => { if (icon === undefined) invoke('servers.getIcon', id).then((v) => setServerIcon(id, v ?? null)).catch(() => {}) }, [id, icon])
  return icon ?? null
}
