import { readFileSync } from 'node:fs'
import { describe, expect, it } from 'vitest'
import { changelog, label, markedVersion, nextVersion, notes, parseCommit } from './version.mjs'

describe('parseCommit', () => {
  it('liest Typ, Scope und Breaking', () => {
    expect(parseCommit('feat(ui): neue Karte')).toMatchObject({ type: 'feat', scope: 'ui', breaking: false })
    expect(parseCommit('fix!: kaputt')).toMatchObject({ type: 'fix', breaking: true })
    expect(parseCommit('chore: x\n\nBREAKING CHANGE: weg')).toMatchObject({ breaking: true })
    expect(parseCommit('irgendwas')).toMatchObject({ type: 'other' })
  })
})

describe('nextVersion', () => {
  const base = { lastStable: '2.2.0', channel: 'stable' }
  it('zählt immer nur die letzte Stelle hoch, egal was in den Commits steht', () => {
    for (const m of ['fix: a', 'feat: b', 'perf: c', 'feat!: d', 'fix: e\n\nBREAKING CHANGE: f', 'fix: g\n\nRelease-As: 3.0.0']) expect(nextVersion({ ...base, messages: [m, 'feat: x'] })).toBe('2.2.1')
    expect(nextVersion({ lastStable: '2.2.9', channel: 'stable', messages: ['feat: a'] })).toBe('2.2.10')
  })
  it('größeres Update nur mit Eintrag, die letzte Stelle beginnt bei 0', () => {
    expect(nextVersion({ lastStable: '2.1.4', channel: 'stable', messages: ['fix: a'], marked: '2.2.0' })).toBe('2.2.0')
    expect(nextVersion({ lastStable: '2.1.4', channel: 'stable', messages: ['docs: a'], marked: '2.2.0' })).toBe('2.2.0')
  })
  it('ein schon veröffentlichter Eintrag wirkt nicht mehr', () => {
    expect(nextVersion({ ...base, messages: ['fix: a'], marked: '2.2.0' })).toBe('2.2.1')
    expect(nextVersion({ ...base, messages: ['docs: a'], marked: '2.2.0' })).toBeNull()
  })
  it('nur chore/docs = kein Release', () => expect(nextVersion({ ...base, messages: ['chore: x', 'docs: y', 'ci: z'] })).toBeNull())
  it('erster Release', () => expect(nextVersion({ lastStable: null, messages: ['feat: a'], channel: 'stable' })).toBe('0.1.0'))
  it('Beta zählt hoch', () => {
    expect(nextVersion({ ...base, channel: 'beta', messages: ['feat: a'] })).toBe('2.2.1-beta.1')
    expect(nextVersion({ ...base, channel: 'beta', messages: ['fix: a'], existingBetaTags: ['2.2.1-beta.1', '2.2.1-beta.2', '2.3.0-beta.9'] })).toBe('2.2.1-beta.3')
    expect(nextVersion({ ...base, channel: 'beta', messages: ['fix: a'], marked: '2.3.0', existingBetaTags: ['2.3.0-beta.9'] })).toBe('2.3.0-beta.10')
  })
})

describe('release.toml', () => {
  it('liest nur den Eintrag, nicht die Kommentare', () => {
    expect(markedVersion('# groesser = "9.9"\ngroesser = "2.3"  # neu\n')).toBe('2.3.0')
    expect(markedVersion('')).toBeNull()
    expect(() => markedVersion('groesser = "2.3.1"')).toThrow('release.toml')
    expect(() => markedVersion('groesser = 2.3')).toThrow('release.toml')
  })
  it('die Datei im Repository ist gültig', () => expect(markedVersion(readFileSync('release.toml', 'utf8'))).toMatch(/^\d+\.\d+\.0$/))
})

describe('Name und Changelog', () => {
  it('größere Updates heißen ohne die letzte Null', () => expect([label('2.2.0'), label('2.2.1'), label('2.10.0'), label('2.2.0-beta.1')]).toEqual(['2.2', '2.2.1', '2.10', '2.2.0-beta.1']))
  it('gruppiert das Changelog', () => {
    const c = changelog(['feat(ui): Dark Mode', 'fix: Absturz beim Start', 'chore: x'])
    expect(c).toContain('### Neu')
    expect(c).toContain('- **ui:** Dark Mode')
    expect(c).toContain('### Fehlerbehebungen')
    expect(c).not.toContain('chore')
  })
})

describe('notes', () => {
  it('hängt an einen eigenen Text keinen Lückenfüller an', () => {
    expect(notes('**Neu**\n', ['Logo getauscht'])).toBe('**Neu**')
    expect(notes('', ['Logo getauscht'])).toBe('Kleinere Verbesserungen.')
    expect(notes('**Neu**', ['fix: Absturz'])).toBe('**Neu**\n\n### Fehlerbehebungen\n- Absturz')
  })
})
