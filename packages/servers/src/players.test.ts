import { mkdtempSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { describe, expect, it } from 'vitest'
import { PlayerTracker, playerCommand } from './players'

const file = () => join(mkdtempSync(join(tmpdir(), 'trm-pl-')), 'players.json')

describe('PlayerTracker', () => {
  it('zählt Sitzungen und Spielzeit', () => {
    let t = 1000
    const p = new PlayerTracker(file(), () => t)
    p.join('Steve')
    t += 60_000
    expect(p.list()[0]).toMatchObject({ name: 'Steve', online: true, playMs: 60_000, sessions: 1 })
    p.leave('Steve')
    t += 5000
    p.join('Steve')
    t += 30_000
    p.leaveAll()
    const e = p.list()[0]!
    expect(e).toMatchObject({ online: false, sessions: 2, playMs: 90_000, firstSeen: 1000 })
  })
  it('bleibt nach einem Neustart erhalten', () => {
    const f = file()
    const a = new PlayerTracker(f, () => 5)
    a.join('Alex')
    a.leave('Alex')
    expect(new PlayerTracker(f).list()[0]?.name).toBe('Alex')
  })
  it('sortiert Online-Spieler zuerst', () => {
    let t = 0
    const p = new PlayerTracker(file(), () => t)
    p.join('A'); t = 10; p.leave('A'); t = 20; p.join('B')
    expect(p.list().map((x) => x.name)).toEqual(['B', 'A'])
  })
})

describe('playerCommand', () => {
  it('baut Java-Befehle', () => {
    expect(playerCommand('java', 'kick', 'Steve', 'AFK')).toBe('kick Steve AFK')
    expect(playerCommand('java', 'gamemode', 'Steve', 'creative')).toBe('gamemode creative Steve')
    expect(playerCommand('java', 'whitelistAdd', 'Steve')).toBe('whitelist add Steve')
    expect(playerCommand('java', 'tp', 'Steve', 'Alex')).toBe('tp Steve Alex')
  })
  it('baut Bedrock-Befehle mit Leerzeichen im Namen', () => {
    expect(playerCommand('bedrock', 'op', 'Steve Smith')).toBe('op "Steve Smith"')
    expect(playerCommand('bedrock', 'whitelistAdd', 'Steve')).toBe('allowlist add Steve')
  })
  it('verhindert Befehls-Einschleusung', () => {
    expect(() => playerCommand('java', 'op', 'Steve\nstop')).toThrow()
    expect(() => playerCommand('java', 'op', 'Steve; stop')).toThrow()
    expect(() => playerCommand('java', 'op', 'a b')).toThrow()
    expect(() => playerCommand('java', 'gamemode', 'Steve', 'creative\nstop')).toThrow()
    expect(playerCommand('java', 'kick', 'Steve', 'grund\nop evil')).toBe('kick Steve grund op evil')
    expect(playerCommand('java', 'say', 'Hallo\nstop')).toBe('say Hallo stop')
  })
})

describe('Spielerprofil', () => {
  it('berechnet Sitzungen, Rang, Anteil und Verteilung nach Stunde und Wochentag', async () => {
    const { mkdtempSync } = await import('node:fs'); const { tmpdir } = await import('node:os'); const { join } = await import('node:path')
    const { PlayerTracker } = await import('./players')
    const dir = mkdtempSync(join(tmpdir(), 'prof-'))
    let now = new Date('2026-06-08T20:00:00').getTime() // Montag
    const t = new PlayerTracker(join(dir, 'p.json'), () => now)
    t.join('Alice'); now += 90 * 60_000; t.leave('Alice') // 20:00–21:30
    t.join('Bob'); now += 30 * 60_000; t.leave('Bob')
    now += 24 * 3600_000; t.join('Alice'); now += 60 * 60_000; t.leave('Alice') // Dienstag 21:30–22:30
    const p = t.profile('Alice')!
    expect(p.entry.sessions).toBe(2)
    expect(p.avgMs).toBe(75 * 60_000); expect(p.longestMs).toBe(90 * 60_000)
    expect(p.rank).toBe(1); expect(p.share).toBeCloseTo(150 / 180, 2)
    expect(p.byHour[20]).toBe(60); expect(p.byHour[21]).toBe(30); expect(p.byHour[22]).toBe(60)
    expect(p.byWeekday[0]).toBe(90); expect(p.byWeekday[1]).toBe(60)
    expect(p.recent).toHaveLength(2); expect(p.recent[0]!.end).toBeGreaterThan(p.recent[1]!.end)
    expect(t.profile('Unbekannt')).toBeNull()
    // übersteht einen Neustart der App
    const again = new PlayerTracker(join(dir, 'p.json'), () => now)
    expect(again.profile('Alice')!.recent).toHaveLength(2)
  })
})
