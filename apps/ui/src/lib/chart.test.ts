import { describe, expect, it } from 'vitest'
import type { StatDay } from '@trm/core'
import { buckets, delta, ticks } from './chart'
import { span } from './duo'

const day = (i: number, players = 2): StatDay => ({ date: new Date(Date.UTC(2026, 0, 5 + i, 12)).toISOString().slice(0, 10), players, playMs: 1000, peak: i % 5, runMs: 10, sleepMs: 0, crashes: i === 3 ? 1 : 0 })

describe('Statistik', () => {
  it('nimmt runde Achsenschritte und lässt oben Platz', () => {
    expect(ticks(0)).toEqual([0, 1])
    expect(ticks(3)).toEqual([0, 1, 2, 3])
    expect(ticks(17)).toEqual([0, 5, 10, 15, 20])
    expect(ticks(230).at(-1)).toBeGreaterThanOrEqual(230)
  })
  it('fasst lange Zeiträume nach Wochen zusammen, ohne etwas zu verlieren', () => {
    const d = Array.from({ length: 90 }, (_, i) => day(i))
    expect(buckets(d.slice(0, 30)).weekly).toBe(false)
    const w = buckets(d)
    expect(w.weekly).toBe(true)
    expect(w.list).toHaveLength(13)
    expect(w.list.reduce((a, b) => a + b.playMs, 0)).toBe(90_000)
    expect(w.list[0]).toMatchObject({ from: '2026-01-05', to: '2026-01-11', players: 2, crashes: 1, peak: 4 })
  })
  it('vergleicht nur, wenn es etwas zu vergleichen gibt', () => {
    expect(delta(5, 0)).toBeNull()
    expect(delta(5, 10)).toBe(-50)
    expect([span(90_000), span(3_600_000), span(5_400_000), span(400 * 3_600_000)]).toEqual(['2 min', '1 h', '1 h 30 min', '400 h'])
  })
})
