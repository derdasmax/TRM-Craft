import { useCallback } from 'react'
import { useStore } from './store'

export type Duo = (de: string, en: string) => string
/** Deutsch und Englisch nebeneinander, dort wo der Text gebraucht wird. */
export function useDuo(): Duo {
  const en = useStore((s) => s.settings.language === 'en')
  return useCallback((de, eng) => (en ? eng : de), [en])
}

/** Dauer in Stunden oder Minuten, kurz genug für eine Kachel. */
export function span(ms: number): string {
  const min = Math.round(ms / 60_000)
  if (min < 60) return `${min} min`
  const h = min / 60
  return h < 10 ? `${Math.floor(h)} h ${min % 60 ? `${min % 60} min` : ''}`.trim() : `${Math.round(h)} h`
}
