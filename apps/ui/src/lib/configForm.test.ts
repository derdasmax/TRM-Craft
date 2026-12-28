import { describe, expect, it } from 'vitest'
import type { ConfigEntry } from '@trm/core'
import { groupEntries, nice, parseList, sameValue } from './configForm'

const e = (path: string, comment?: string): ConfigEntry => ({ path: path.split('.'), kind: 'text', value: 'x', line: 1, comment, fixed: false })

describe('Einstellungen als Formular', () => {
  it('macht aus Schlüsseln lesbare Namen', () => {
    expect([nice('max-players_perWorld'), nice('showAFKPlayers'), nice('motd'), nice('MAX_HEALTH'), nice('')]).toEqual(['Max players per world', 'Show AFKPlayers', 'Motd', 'Max health', ''])
  })
  it('gruppiert nach Überschrift und sucht auch in Erklärungen', () => {
    const list = [e('debug'), e('spawn.delay', 'Wartezeit in Sekunden'), e('spawn.world'), e('chat.format')]
    expect(groupEntries(list).map((g) => [g.title, g.entries.length])).toEqual([['', 1], ['Spawn', 2], ['Chat', 1]])
    expect(groupEntries(list, 'WARTEZEIT').flatMap((g) => g.entries)).toHaveLength(1)
  })
  it('lässt Zahlen in Listen Zahlen bleiben', () => {
    expect(parseList('1\n 2 \n\n3', [5])).toEqual([1, 2, 3])
    expect(parseList('1\nb', [5])).toEqual(['1', 'b'])
    expect(parseList('1', ['a'])).toEqual(['1'])
    expect(sameValue([1, 2], [1, 2]) && !sameValue('1', 1)).toBe(true)
  })
})
