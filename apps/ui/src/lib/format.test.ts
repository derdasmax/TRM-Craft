import { afterEach, describe, expect, it } from 'vitest'
import { clock, dateTime, fileSize, num } from './format'

afterEach(() => { document.documentElement.lang = '' })
describe('Zahlen und Zeiten', () => {
  it('folgen der Sprache der App, nicht der des Systems', () => {
    const t = new Date(2026, 11, 28, 15, 5).getTime()
    document.documentElement.lang = 'de'
    expect([num(4.14, 1), clock(t), dateTime(t)]).toEqual(['4,1', '15:05', '28.12.2026, 15:05'])
    document.documentElement.lang = 'en'
    expect([num(4.14, 1), clock(t), dateTime(t)]).toEqual(['4.1', '15:05', '28 Dec 2026, 15:05'])
  })
  it('zeigt Größen lesbar', () => {
    document.documentElement.lang = 'de'
    expect([90, 1229, 410_000_000, 4.5 * 1024 ** 3].map(fileSize)).toEqual(['90 B', '1,2 KB', '391 MB', '4,5 GB'])
  })
})
