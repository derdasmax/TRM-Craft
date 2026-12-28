import { lineLevel, type Level } from './mccolors'

const SIZE = 40
export interface Group { key: number; lines: string[] }

/**
 * Teilt die Konsole in feste Stücke. Der Schlüssel kommt von der laufenden Zeilennummer (`base` zählt, was vorn schon weggefallen ist).
 * So bleibt beim Anhängen und Abschneiden alles stehen, nur das letzte Stück wächst.
 */
export function groupLines(lines: string[], base: number, filter: 'all' | Level, query: string): Group[] {
  const q = query.trim().toLowerCase()
  const out: Group[] = []
  lines.forEach((l, i) => {
    if (filter !== 'all') { const v = lineLevel(l); if (v !== filter && !(filter === 'warn' && v === 'error')) return }
    if (q && !l.toLowerCase().includes(q)) return
    const key = Math.floor((base + i) / SIZE)
    const last = out.at(-1)
    if (last?.key === key) last.lines.push(l)
    else out.push({ key, lines: [l] })
  })
  return out
}

/** Verlauf der Befehle: -1 ist die leere Zeile, weiter hinunter geht es nicht. */
export const stepHistory = (at: number, step: 1 | -1, length: number): number => Math.max(-1, Math.min(length - 1, at + step))
