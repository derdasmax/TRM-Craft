import { mkdtempSync, readFileSync, writeFileSync, existsSync, mkdirSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { createHash } from 'node:crypto'
import { describe, expect, it } from 'vitest'
import { collect } from './release-files.mjs'
import { setVersion } from './set-version.mjs'

const build = (v, skip = []) => {
  const d = mkdtempSync(join(tmpdir(), 'trm-rel-'))
  mkdirSync(join(d, 'bundle'))
  for (const f of [`TRM-Craft_${v}_x64-setup.exe`, `TRM-Craft_${v}_x64_de-DE.msi`, `TRM-Craft_${v}_amd64.deb`, `TRM-Craft_${v}_amd64.AppImage`]) {
    if (skip.some((s) => f.endsWith(s))) continue
    writeFileSync(join(d, 'bundle', f), `inhalt ${f}`)
    if (!skip.includes('sig')) writeFileSync(join(d, 'bundle', `${f}.sig`), `sig-${f}\n`)
  }
  return d
}

describe('Release-Dateien', () => {
  it('stabile Version: alle Pakete, beide Kanäle der Electron-Version', () => {
    const d = build('2.0.0'), out = join(d, 'out')
    expect(collect('2.0.0', join(d, 'bundle'), out, '- neu', '2026-12-27T00:00:00.000Z')).toHaveLength(4)
    const j = JSON.parse(readFileSync(join(out, 'latest.json'), 'utf8'))
    expect(j).toMatchObject({ version: '2.0.0', notes: '- neu' })
    expect(Object.keys(j.platforms).sort()).toEqual(['linux-x86_64', 'linux-x86_64-appimage', 'linux-x86_64-deb', 'windows-x86_64', 'windows-x86_64-msi', 'windows-x86_64-nsis'])
    expect(j.platforms['linux-x86_64-deb']).toEqual({ signature: 'sig-TRM-Craft_2.0.0_amd64.deb', url: 'https://github.com/derdasmax/TRM-Craft/releases/download/v2.0.0/trm-craft_2.0.0_amd64.deb' })
    const yml = readFileSync(join(out, 'latest.yml'), 'utf8')
    const exe = readFileSync(join(out, 'TRM-Craft-Setup-2.0.0.exe'))
    expect(yml).toContain(`path: TRM-Craft-Setup-2.0.0.exe\nsha512: ${createHash('sha512').update(exe).digest('base64')}`)
    expect(yml).toContain(`size: ${exe.length}`)
    expect(readFileSync(join(out, 'beta.yml'), 'utf8')).toBe(yml)
  })
  it('Beta: ohne MSI und ohne latest.yml', () => {
    const d = build('2.1.0-beta.1', ['.msi']), out = join(d, 'out')
    expect(collect('2.1.0-beta.1', join(d, 'bundle'), out, '')).toHaveLength(3)
    expect(existsSync(join(out, 'latest.yml'))).toBe(false)
    expect(existsSync(join(out, 'beta.yml'))).toBe(true)
  })
  it('fehlende Datei oder Signatur bricht ab', () => {
    const a = build('2.0.0', ['.deb'])
    expect(() => collect('2.0.0', join(a, 'bundle'), join(a, 'out'), '')).toThrow('*.deb')
    const b = build('2.0.0', ['sig'])
    expect(() => collect('2.0.0', join(b, 'bundle'), join(b, 'out'), '')).toThrow('Signatur')
  })
})

describe('Version setzen', () => {
  it('ändert nur die Version des Workspace', () => {
    const t = readFileSync('Cargo.toml', 'utf8')
    const n = setVersion(t, '2.3.4')
    expect(n).toContain('version = "2.3.4"')
    expect(n.split('\n').filter((l, i) => l !== t.split('\n')[i])).toHaveLength(1)
    expect(() => setVersion(t, '2.3')).toThrow('Ungültige')
    expect(() => setVersion('[package]', '2.3.4')).toThrow('fehlt')
  })
})
