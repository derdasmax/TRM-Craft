import { describe, expect, it } from 'vitest'
import { groupLines, stepHistory } from './consoleView'
import { mergeLogs } from './store'

describe('Konsole', () => {
  const lines = Array.from({ length: 100 }, (_, i) => `[12:00:00 ${i % 10 === 0 ? 'WARN' : 'INFO'}]: Zeile ${i}`).map((l) => l.replace(/ (WARN|INFO)\]/, '] [Server thread/$1]'))
  it('behält beim Abschneiden vorn die Schlüssel der übrigen Stücke', () => {
    const a = groupLines(lines, 0, 'all', '')
    const b = groupLines([...lines.slice(40), 'neu'], 40, 'all', '')
    expect(b.map((g) => g.key)).toEqual([1, 2])
    expect(b[0]).toEqual(a[1])
  })
  it('filtert nach Stufe und Suche', () => {
    expect(groupLines(lines, 0, 'warn', '').flatMap((g) => g.lines)).toHaveLength(10)
    expect(groupLines(lines, 0, 'all', 'zeile 99').flatMap((g) => g.lines)).toHaveLength(1)
  })
  it('Pfeil runter geht nie unter die leere Zeile (früher verschwand der Verlauf)', () => {
    expect(stepHistory(-1, -1, 3)).toBe(-1)
    expect(stepHistory(stepHistory(-1, -1, 3), 1, 3)).toBe(0)
    expect(stepHistory(2, 1, 3)).toBe(2)
    expect(stepHistory(-1, 1, 0)).toBe(-1)
  })
  it('Zeilen, die beim Laden ankommen, gehen nicht verloren und stehen nicht doppelt da', () => {
    expect(mergeLogs(['a', 'b', 'c'], ['b', 'c', 'd'])).toEqual(['a', 'b', 'c', 'd'])
    expect(mergeLogs(['a', 'b'], ['c'])).toEqual(['a', 'b', 'c'])
    expect(mergeLogs(['a', 'x'], ['x', 'x'])).toEqual(['a', 'x', 'x'])
    expect(mergeLogs([], ['c'])).toEqual(['c'])
  })
})
