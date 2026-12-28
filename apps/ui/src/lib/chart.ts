import type { StatDay } from '@trm/core'

/** Glatte Achse: 0, dann zwei bis vier gleiche Schritte auf runden Zahlen. */
export function ticks(max: number): number[] {
  if (max <= 0) return [0, 1]
  const raw = max / 4
  const p = 10 ** Math.floor(Math.log10(raw))
  const step = Math.max(1, [1, 2, 5, 10].map((f) => f * p).find((s) => s >= raw) ?? 10 * p)
  const out: number[] = []
  for (let v = 0; v < max + step; v += step) out.push(Math.round(v))
  return out
}

export interface Bucket { from: string; to: string; players: number; playMs: number; peak: number; runMs: number; crashes: number }

/** Über 60 Tage wird je Kalenderwoche zusammengefasst (Montag bis Sonntag). „Spieler“ ist dann der Schnitt je Tag. */
export function buckets(days: StatDay[]): { weekly: boolean; list: Bucket[] } {
  const one = (d: StatDay): Bucket => ({ from: d.date, to: d.date, players: d.players, playMs: d.playMs, peak: d.peak, runMs: d.runMs, crashes: d.crashes })
  if (days.length <= 60) return { weekly: false, list: days.map(one) }
  const list: (Bucket & { n: number })[] = []
  for (const d of days) {
    const last = list.at(-1)
    if (!last || new Date(`${d.date}T12:00:00`).getDay() === 1) { list.push({ ...one(d), n: 1 }); continue }
    last.to = d.date; last.n++
    last.players += d.players; last.playMs += d.playMs; last.runMs += d.runMs; last.crashes += d.crashes
    last.peak = Math.max(last.peak, d.peak)
  }
  return { weekly: true, list: list.map(({ n, ...b }) => ({ ...b, players: Math.round((b.players / n) * 10) / 10 })) }
}

/** Veränderung gegenüber dem Zeitraum davor in Prozent, sonst nichts. */
export const delta = (now: number, before: number): number | null => (before > 0 ? Math.round(((now - before) / before) * 100) : null)
