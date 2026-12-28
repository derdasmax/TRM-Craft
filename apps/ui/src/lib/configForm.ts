import type { ConfigEntry, ConfigValue } from '@trm/core'

/** Aus `max-players_perWorld` wird „Max players per world“. */
export function nice(key: string): string {
  const s = key.replace(/([a-z\d])([A-Z])/g, '$1 $2').replace(/[-_.]+/g, ' ').trim()
  if (!s) return key
  const low = s === s.toUpperCase() && s.length > 4 ? s.toLowerCase() : s
  return low.charAt(0).toUpperCase() + low.slice(1).replace(/ [A-Z](?=[a-z])/g, (m) => m.toLowerCase())
}

export interface EntryGroup { key: string; title: string; entries: ConfigEntry[] }

/** Fasst Werte unter ihrer Überschrift zusammen, in der Reihenfolge der Datei. */
export function groupEntries(list: ConfigEntry[], filter = ''): EntryGroup[] {
  const q = filter.trim().toLowerCase()
  const out = new Map<string, EntryGroup>()
  for (const e of list) {
    if (q && !`${e.path.join('.')} ${nice(e.path.at(-1) ?? '')} ${e.comment ?? ''}`.toLowerCase().includes(q)) continue
    const head = e.path.slice(0, -1), key = head.join('.')
    const g = out.get(key) ?? { key, title: head.map(nice).join(' › '), entries: [] }
    g.entries.push(e)
    out.set(key, g)
  }
  return [...out.values()]
}

/** Zeilen zu Liste. Waren alle Einträge vorher Zahlen, bleiben Zahlen Zahlen. */
export function parseList(text: string, before: ConfigValue): ConfigValue {
  const rows = text.split('\n').map((x) => x.trim()).filter(Boolean)
  const numbers = Array.isArray(before) && before.length > 0 && before.every((x) => typeof x === 'number')
  return numbers && rows.every((r) => Number.isFinite(Number(r))) ? rows.map(Number) : rows
}

export const sameValue = (a: ConfigValue, b: ConfigValue) => JSON.stringify(a) === JSON.stringify(b)
