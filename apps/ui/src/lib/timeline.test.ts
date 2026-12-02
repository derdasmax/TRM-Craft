import { describe, expect, it } from 'vitest'
import { buildTimeline, dayLabel, relative } from './timeline'

const NOW = new Date('2026-06-10T15:00:00').getTime()
const at = (d: string, size = 100, label?: string) => ({ file: `${d}.zip`, size, created: new Date(d).getTime(), label })

describe('Zeitmaschine', () => {
  it('Tagesnamen', () => {
    expect(dayLabel(new Date('2026-06-10T08:00:00').getTime(), NOW)).toBe('Heute')
    expect(dayLabel(new Date('2026-06-09T23:00:00').getTime(), NOW)).toBe('Gestern')
    expect(dayLabel(new Date('2026-05-01T10:00:00').getTime(), NOW)).toMatch(/2026/)
  })
  it('relative Zeit', () => {
    expect(relative(NOW - 10_000, NOW)).toBe('gerade eben')
    expect(relative(NOW - 5 * 60_000, NOW)).toBe('vor 5 Min.')
    expect(relative(NOW - 3 * 3600_000, NOW)).toBe('vor 3 Std.')
    expect(relative(NOW - 2 * 86_400_000, NOW)).toBe('vor 2 Tagen')
  })
  it('neu → alt, nach Tag gruppiert, mit Größenänderung', () => {
    const t = buildTimeline([at('2026-06-08T10:00:00', 100), at('2026-06-10T09:00:00', 150), at('2026-06-10T12:00:00', 180, 'vor-wiederherstellung')], NOW)
    expect(t.map((d) => d.label)).toEqual(['Heute', expect.any(String)])
    expect(t[0]!.entries.map((e) => e.b.created > 0)).toEqual([true, true])
    expect(t[0]!.entries[0]!.b.size).toBe(180)
    expect(t[0]!.entries[0]!.delta).toBe(30)
    expect(t[0]!.entries[0]!.kind).toBe('sicherheit')
    expect(t[1]!.entries[0]!.delta).toBeNull()
  })
  it('leere Liste', () => { expect(buildTimeline([], NOW)).toEqual([]) })
})
