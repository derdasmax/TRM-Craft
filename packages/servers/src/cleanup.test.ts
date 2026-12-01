import { existsSync, mkdirSync, mkdtempSync, readFileSync, utimesSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { describe, expect, it } from 'vitest'
import { applyCleanup, emptyTrash, restoreFromTrash, scanStorage, sizeOf, trashList, type CleanupInput } from './cleanup'

const DAY = 86_400_000
const NOW = 2_000_000_000_000
const file = (p: string, bytes: number, ageDays = 0, content?: string) => { mkdirSync(join(p, '..'), { recursive: true }); writeFileSync(p, content ?? 'x'.repeat(bytes)); const t = (NOW - ageDays * DAY) / 1000; utimesSync(p, t, t) }

function world() {
  const dataDir = mkdtempSync(join(tmpdir(), 'trm-clean-'))
  const serversDir = join(dataDir, 'servers'); const runtimesDir = join(dataDir, 'runtimes')
  const a = join(serversDir, 'a'); const b = join(serversDir, 'b')
  // Server A (läuft nicht): Welt, Backups, Logs, Crash, Mods
  file(join(a, 'world', 'level.dat'), 5000); file(join(a, 'world', 'region', 'r.0.0.mca'), 8000)
  file(join(a, 'logs', 'latest.log'), 100, 0); file(join(a, 'logs', '2020-01-01-1.log.gz'), 300, 60)
  file(join(a, 'crash-reports', 'crash-old.txt'), 400, 40); file(join(a, 'crash-reports', 'crash-new.txt'), 400, 1)
  file(join(a, 'server.part'), 700, 1)
  file(join(a, 'mods', 'x-1.jar'), 0, 5, 'GLEICH'); file(join(a, 'mods', 'x-2.jar'), 0, 1, 'GLEICH'); file(join(a, 'mods', 'y.jar'), 0, 1, 'ANDERS')
  file(join(a, '.trm', 'map', 'world_alt', 'tile.png'), 900)
  for (let i = 0; i < 5; i++) file(join(dataDir, 'backups', 'a', `b${i}.zip`), 1000, i) // b0 ist das neueste
  // Server B läuft
  file(join(b, 'world', 'level.dat'), 100); file(join(b, 'logs', '2020-01-01-1.log.gz'), 300, 60); file(join(b, 'crash-reports', 'crash-old.txt'), 400, 40)
  file(join(dataDir, 'backups', 'b', 'only.zip'), 1000, 90)
  // Ordner eines gelöschten Servers, Java
  file(join(serversDir, 'geloescht', 'world', 'level.dat'), 4000)
  file(join(runtimesDir, 'java-21', 'bin', 'java.exe'), 6000); file(join(runtimesDir, 'java-8', 'bin', 'java.exe'), 6000); file(join(runtimesDir, 'java-17.part'), 50)
  file(join(dataDir, 'cache', 'dl.tmp'), 1200)
  const input: CleanupInput = {
    dataDir, runtimesDir, serversDir, now: NOW,
    servers: [
      { id: 'a', name: 'Server A', dir: a, backupDir: join(dataDir, 'backups', 'a'), keep: 2, running: false, javaMajor: 21 },
      { id: 'b', name: 'Server B', dir: b, backupDir: join(dataDir, 'backups', 'b'), keep: 5, running: true, javaMajor: 21 },
    ],
  }
  return { input, a, b, dataDir }
}
const labels = (items: { label: string }[]) => items.map((x) => x.label)

describe('Speicher-Aufräumer: Scan', () => {
  it('findet alles Aufräumbare, aber nichts Geschütztes', () => {
    const { input } = world(); const r = scanStorage(input)
    const l = labels(r.items).join('\n')
    expect(l).toContain('b2.zip'); expect(l).toContain('b3.zip'); expect(l).toContain('b4.zip')           // über der Regel (keep 2)
    expect(l).not.toContain('b0.zip'); expect(l).not.toContain('b1.zip')                                 // behalten
    expect(l).toContain('Java 8'); expect(l).not.toContain('Java 21')                                    // unbenutzt / benutzt
    expect(l).toContain('2020-01-01-1.log.gz'); expect(l).not.toContain('latest.log')
    expect(l).toContain('crash-old.txt'); expect(l).not.toContain('crash-new.txt')
    expect(l).toContain('server.part'); expect(l).toContain('geloescht'); expect(l).toContain('Zwischenspeicher')
    expect(l).toContain('world_alt')                                                                      // Kacheln einer gelöschten Welt
    expect(l).toContain('x-1.jar'); expect(l).not.toContain('x-2.jar'); expect(l).not.toContain('y.jar')  // doppelte Mod, die jüngste bleibt
  })
  it('rührt laufende Server nicht an (kein Log, kein Crash-Report, kein Backup-Rest) — außer dem Backup-Regelwerk, das hier nichts findet', () => {
    const { input } = world(); const r = scanStorage(input)
    expect(r.items.filter((x) => x.serverId === 'b')).toEqual([])
  })
  it('das neueste Backup bleibt immer, auch bei Regel „0“ oder wenn es das einzige ist', () => {
    const { input } = world(); input.servers[0]!.keep = 0
    const l = labels(scanStorage(input).items); expect(l).not.toContain('Altes Backup „b0.zip“')
    expect(l).toContain('Altes Backup „b1.zip“')
  })
  it('Welten und Server-Dateien werden nie vorgeschlagen', () => {
    const { input, a } = world(); const paths = scanStorage(input).items.map((x) => x.path)
    expect(paths.some((p) => p.includes(join(a, 'world')))).toBe(false)
  })
  it('zeigt die Aufteilung nach Bereichen und die Summe zum Sparen', () => {
    const { input } = world(); const r = scanStorage(input)
    const m = Object.fromEntries(r.breakdown.map((b) => [b.key, b.bytes]))
    expect(m.worlds).toBe(5000 + 8000 + 100); expect(m.backups).toBeGreaterThan(5000); expect(m.java).toBe(12000)
    expect(r.reclaimable).toBe(r.items.filter((x) => !x.risky).reduce((n, x) => n + x.bytes, 0))
    expect(r.items.find((x) => x.kind === 'orphan-server')?.risky).toBe(true) // Welten gelöschter Server: nicht vorausgewählt
    expect(sizeOf(join(input.dataDir, 'nichts'))).toBe(0)
  })
})

describe('Speicher-Aufräumer: Aufräumen und Papierkorb', () => {
  it('verschiebt in den Papierkorb, stellt wieder her und leert nach 7 Tagen', () => {
    const { input, dataDir } = world(); const r = scanStorage(input)
    const item = r.items.find((x) => x.label.includes('b3.zip'))!
    const out = applyCleanup(input, [item.id], NOW)
    expect(out.removed).toBe(1); expect(existsSync(item.path)).toBe(false); expect(trashList(dataDir)).toHaveLength(1)
    expect(restoreFromTrash(dataDir, trashList(dataDir)[0]!.id)).toBe(true); expect(existsSync(item.path)).toBe(true)
    applyCleanup(input, [item.id], NOW)
    expect(emptyTrash(dataDir, 7, NOW + 3 * DAY)).toBe(0); expect(trashList(dataDir)).toHaveLength(1)
    expect(emptyTrash(dataDir, 7, NOW + 8 * DAY)).toBe(1); expect(trashList(dataDir)).toHaveLength(0)
  })
  it('löscht nichts, was der Scan nicht selbst vorgeschlagen hat (geschützte Dinge, erfundene Pfade)', () => {
    const { input, a, dataDir } = world()
    const fake = scanStorage(input).items[0]!
    const out = applyCleanup(input, ['0000000000000000', 'x'.repeat(16), 'world', fake.id.replace(/./, 'z')], NOW)
    expect(out.removed).toBe(0); expect(existsSync(join(a, 'world', 'level.dat'))).toBe(true); expect(existsSync(join(dataDir, 'backups', 'a', 'b0.zip'))).toBe(true)
  })
  it('alles aufräumen (ohne riskante) lässt Welten, laufenden Server und neuestes Backup unberührt', () => {
    const { input, a, b, dataDir } = world()
    const ids = scanStorage(input).items.filter((x) => !x.risky).map((x) => x.id)
    const out = applyCleanup(input, ids, NOW); expect(out.removed).toBe(ids.length)
    for (const keep of [join(a, 'world', 'level.dat'), join(a, 'world', 'region', 'r.0.0.mca'), join(b, 'world', 'level.dat'), join(b, 'logs', '2020-01-01-1.log.gz'), join(dataDir, 'backups', 'a', 'b0.zip'), join(dataDir, 'backups', 'b', 'only.zip'), join(a, 'mods', 'y.jar'), join(a, 'mods', 'x-2.jar'), join(dataDir, 'runtimes', 'java-21', 'bin', 'java.exe'), join(dataDir, 'servers', 'geloescht', 'world', 'level.dat')]) expect(existsSync(keep), keep).toBe(true)
    expect(existsSync(join(dataDir, 'runtimes', 'java-8'))).toBe(false)
    expect(readFileSync(join(dataDir, 'trash', 'manifest.json'), 'utf8')).toContain('b4.zip')
    expect(scanStorage(input).items.filter((x) => !x.risky)).toEqual([]) // danach gibt es nichts mehr aufzuräumen
  })
})
