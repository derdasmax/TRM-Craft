import type { BackupInfo } from '@trm/core'
import { locale } from './format'

export interface TimelineEntry { b: BackupInfo; delta: number | null; kind: 'manuell' | 'sicherheit' | 'zeitplan' | 'normal' }
export interface TimelineDay { key: string; label: string; entries: TimelineEntry[] }

const DAY = 86_400_000
const startOf = (t: number) => { const d = new Date(t); d.setHours(0, 0, 0, 0); return d.getTime() }

export function dayLabel(t: number, now = Date.now()): string {
  const diff = Math.round((startOf(now) - startOf(t)) / DAY)
  if (diff === 0) return 'Heute'
  if (diff === 1) return 'Gestern'
  if (diff < 7) return new Date(t).toLocaleDateString(locale(), { weekday: 'long' })
  return new Date(t).toLocaleDateString(locale(), { day: 'numeric', month: 'long', year: 'numeric' })
}

export function relative(t: number, now = Date.now()): string {
  const s = Math.max(0, Math.round((now - t) / 1000))
  if (s < 60) return 'gerade eben'
  if (s < 3600) return `vor ${Math.floor(s / 60)} Min.`
  if (s < 86_400) return `vor ${Math.floor(s / 3600)} Std.`
  const d = Math.floor(s / 86_400)
  return d === 1 ? 'vor 1 Tag' : `vor ${d} Tagen`
}

const kindOf = (label?: string): TimelineEntry['kind'] => (!label ? 'normal' : /sicherheit|vor-wieder|vor dem|safety|^pre-/i.test(label) ? 'sicherheit' : /zeitplan|geplant|auto/i.test(label) ? 'zeitplan' : 'manuell')

/** Sortiert neu → alt, gruppiert nach Tag und berechnet die Größenänderung zur vorherigen (älteren) Sicherung. */
export function buildTimeline(list: BackupInfo[], now = Date.now()): TimelineDay[] {
  const sorted = [...list].sort((a, b) => b.created - a.created)
  const days: TimelineDay[] = []
  sorted.forEach((b, i) => {
    const prev = sorted[i + 1]
    const entry: TimelineEntry = { b, delta: prev ? b.size - prev.size : null, kind: kindOf(b.label) }
    const key = String(startOf(b.created))
    const last = days[days.length - 1]
    if (last && last.key === key) last.entries.push(entry)
    else days.push({ key, label: dayLabel(b.created, now), entries: [entry] })
  })
  return days
}
