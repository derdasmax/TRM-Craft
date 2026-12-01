import { describe, expect, it } from 'vitest'
import type { InstalledMod, Problem, ServerRecord } from '@trm/core'
import { applyFix, findModFile, javaMajorFrom, SAFE_AUTO, type FixerDeps } from './fixer'

const rec = { id: 's1', name: 'Test', port: 25565, ramMb: 4096, edition: 'java', loader: 'fabric', mcVersion: '1.21.4', jvmPreset: 'aikar' } as unknown as ServerRecord
const mods: InstalledMod[] = [
  { file: 'sodium-fabric-0.5.8.jar', enabled: true, size: 1, source: 'modrinth', title: 'Sodium', projectId: 'AANobbMI' },
  { file: 'lithium.jar', enabled: true, size: 1, source: 'manual' },
  { file: 'off.jar', enabled: false, size: 1, source: 'manual' },
]
function deps(over: Partial<FixerDeps> = {}) {
  const log: string[] = []
  const d: FixerDeps = {
    recordOf: () => rec, status: () => 'stopped', update: (_id, p) => { log.push(`update ${JSON.stringify(p)}`) }, setProperties: (_id, v) => { log.push(`props ${JSON.stringify(v)}`) },
    serverDir: () => '/nonexistent', fixJava: async (_id, m) => { log.push(`java ${m}`); return m ?? 21 }, javaRepair: () => { log.push('repair'); return 1 }, restart: async () => { log.push('restart') },
    systemMemory: () => ({ totalMb: 16384, freeMb: 8000 }), findFreePort: async (from) => from + 1, usedPorts: () => [25565, 25566],
    installed: () => mods, toggle: (_id, f, e) => { log.push(`toggle ${f} ${e}`) },
    searchMod: async (_id, q) => (q === 'nichts' ? [] : [{ id: 'P1', source: 'modrinth', slug: q, title: q.toUpperCase() }]), installMod: async (_id, _s, p) => { log.push(`install ${p}`) },
    addFirewall: async () => { log.push('firewall') }, openExternal: (u) => { log.push(`open ${u}`) }, startDoctor: () => { log.push('doctor') }, ...over,
  }
  return { d, log }
}
const prob = (kind: string, args: Record<string, string> = {}): Problem => ({ key: 'k', serverId: 's1', defId: 'x', category: 'mods', title: 't', severity: 'error', explain: '', cause: '', steps: [], fix: { kind: kind as never, label: 'l', args }, params: args, evidence: [], firstSeen: 0, lastSeen: 0, count: 1, status: 'open' })

describe('Lösungen des Error-Assistenten', () => {
  it('rechnet Klassenversion und Hauptversion in Java-Versionen um', () => {
    expect(javaMajorFrom('65.0')).toBe(21); expect(javaMajorFrom('61.0')).toBe(17); expect(javaMajorFrom('52.0')).toBe(8); expect(javaMajorFrom('21')).toBe(21); expect(javaMajorFrom(undefined)).toBeUndefined(); expect(javaMajorFrom('abc')).toBeUndefined()
  })
  it('findet Mod-Dateien über Namen, ID oder Dateiname und ignoriert abgeschaltete', () => {
    expect(findModFile(mods, 'Sodium')?.file).toBe('sodium-fabric-0.5.8.jar'); expect(findModFile(mods, 'lithium')?.file).toBe('lithium.jar')
    expect(findModFile(mods, 'off')).toBeUndefined(); expect(findModFile(mods, 'xy')).toBeUndefined(); expect(findModFile(mods, undefined)).toBeUndefined()
  })
  it('Java: installiert die passende Version', async () => { const { d, log } = deps(); const r = await applyFix(prob('install-java', { need: '65.0' }), d); expect(r.ok).toBe(true); expect(log).toContain('java 21') })
  it('Mod deaktivieren: nur die richtige Datei, ohne sie zu löschen', async () => {
    const { d, log } = deps(); const r = await applyFix(prob('disable-mod', { mod: 'sodium' }), d)
    expect(r.ok).toBe(true); expect(log).toEqual(['toggle sodium-fabric-0.5.8.jar false'])
    const miss = await applyFix(prob('disable-mod', { mod: 'unbekannt' }), d); expect(miss.ok).toBe(false); expect(miss.message).toMatch(/Mod-Doktor/)
  })
  it('Abhängigkeit installieren, mit klarer Meldung wenn nichts gefunden wird', async () => {
    const { d, log } = deps(); expect((await applyFix(prob('install-dependency', { dep: 'fabric-api' }), d)).ok).toBe(true); expect(log).toContain('install P1')
    expect((await applyFix(prob('install-dependency', { dep: 'nichts' }), d)).message).toMatch(/nicht gefunden/)
    expect((await applyFix(prob('install-dependency', {}), d)).ok).toBe(false)
  })
  it('Port ändern: nimmt einen freien, nie einen vergebenen', async () => {
    const { d, log } = deps({ findFreePort: async (from, _u, taken) => { let p = from; while (taken.includes(p)) p++; return p } })
    const r = await applyFix(prob('change-port'), d); expect(log).toEqual(['update {"port":25567}']); expect(r.message).toContain('25567')
  })
  it('RAM: erhöht höchstens bis 75 % des PCs und meldet, wenn es nicht mehr geht', async () => {
    const { d, log } = deps(); await applyFix(prob('raise-ram'), d); expect(log).toEqual(['update {"ramMb":6144}'])
    const small = deps({ systemMemory: () => ({ totalMb: 4096, freeMb: 1000 }) }); const r = await applyFix(prob('raise-ram'), small.d)
    expect(r.ok).toBe(false); expect(small.log).toEqual([])
    const low = deps(); await applyFix(prob('lower-ram'), low.d); expect(low.log).toEqual(['update {"ramMb":2560}'])
  })
  it('session.lock nur bei gestopptem Server', async () => {
    const { d } = deps({ status: () => 'running' }); const r = await applyFix(prob('remove-lock'), d); expect(r.ok).toBe(false); expect(r.message).toMatch(/Stoppe/)
  })
  it('EULA: öffnet nur die Seite und stimmt nie selbst zu', async () => {
    const { d, log } = deps(); const r = await applyFix(prob('eula'), d)
    expect(log).toEqual(['open https://aka.ms/MinecraftEULA']); expect(r.message).toMatch(/nie automatisch/)
    expect(log.some((l) => l.startsWith('props'))).toBe(false)
  })
  it('Einstellung setzen, Firewall, Mod-Doktor, Neustart', async () => {
    const a = deps(); await applyFix(prob('set-property', { key: 'allow-flight', value: 'true' }), a.d); expect(a.log).toEqual(['props {"allow-flight":"true"}'])
    const b = deps(); await applyFix(prob('firewall'), b.d); await applyFix(prob('mod-doctor'), b.d); await applyFix(prob('restart'), b.d); expect(b.log).toEqual(['firewall', 'doctor', 'restart'])
  })
  it('Ohne automatische Lösung kommt eine verständliche Antwort', async () => { const r = await applyFix(prob('none'), deps().d); expect(r.ok).toBe(false) })
  it('„immer automatisch“ umfasst nur ungefährliche Lösungen (nichts mit Mods, Ports oder Firewall)', () => {
    for (const k of ['disable-mod', 'change-port', 'firewall', 'eula', 'install-dependency', 'restart', 'mod-doctor']) expect(SAFE_AUTO.has(k), k).toBe(false)
  })
})
