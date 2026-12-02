import { mkdtempSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { describe, expect, it } from 'vitest'
import { clearCrash, loadCrash, redact, saveCrash } from './crashreport'

describe('Absturzmelder', () => {
  it('entfernt Benutzername, Home-Pfad, IPs und Geheimnisse', () => {
    const r = redact('Error at C:\\Users\\maxim\\AppData\\x.js from 192.168.1.5 token=abcdef123456 password: "hunter22xx"', 'C:\\Users\\maxim', 'maxim')
    expect(r).not.toContain('maxim'); expect(r).not.toContain('192.168'); expect(r).not.toContain('abcdef123456'); expect(r).not.toContain('hunter22xx')
    expect(r).toContain('~')
  })
  it('speichert, lädt und löscht; kaputte Dateien sind „kein Bericht“', () => {
    const d = mkdtempSync(join(tmpdir(), 'crash-')); const f = join(d, 'a', 'c.json')
    expect(loadCrash(f)).toBeNull()
    saveCrash(f, { when: 'x', version: '1', platform: 'win32', kind: 'main', text: 'boom' })
    expect(loadCrash(f)?.text).toBe('boom')
    clearCrash(f); expect(loadCrash(f)).toBeNull()
    saveCrash(f, { when: 'x', version: '1', platform: 'p', kind: 'k', text: 't' }); clearCrash(f)
    rmSync(d, { recursive: true, force: true })
  })
  it('kürzt riesige Berichte', () => { expect(redact('x'.repeat(50_000), '', '').length).toBe(12_000) })
})
