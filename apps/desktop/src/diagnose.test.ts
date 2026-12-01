import { describe, expect, it } from 'vitest'
import { runDiagnose, type DiagDeps } from './diagnose'

const base: DiagDeps = {
  freeDiskGb: () => 200, memory: () => ({ totalMb: 16384, freeMb: 8000 }), javaInstalled: () => [{ major: 21 }],
  servers: () => [{ id: 'a', name: 'A', port: 25565, udp: false, running: false, javaMajor: 21, ramMb: 4096, eula: true, proxy: false }],
  portFree: async () => true, internet: async () => true, dataWritable: () => true, tunnel: () => ({ status: 'stopped' }), sftp: () => ({ enabled: false, running: false, port: 2022 }),
  firewall: async () => ({ supported: true, rules: [{ present: true, port: 25565, protocol: 'TCP' }] }),
}
const st = (c: Awaited<ReturnType<typeof runDiagnose>>, id: string) => c.find((x) => x.id === id)?.status
describe('Diagnose', () => {
  it('alles grün bei gesundem System', async () => { const r = await runDiagnose(base); expect(r.every((c) => c.status === 'ok')).toBe(true); expect(r.length).toBeGreaterThanOrEqual(8) })
  it('findet jedes einzelne Problem und bietet eine Lösung an', async () => {
    const r = await runDiagnose({ ...base, freeDiskGb: () => 1, memory: () => ({ totalMb: 16384, freeMb: 500 }), internet: async () => false, dataWritable: () => false, portFree: async () => false, javaInstalled: () => [],
      servers: () => [{ id: 'a', name: 'A', port: 25565, udp: false, running: false, javaMajor: 21, ramMb: 15000, eula: false, proxy: false }], tunnel: () => ({ status: 'error', error: 'Der Agent ist abgestürzt' }), sftp: () => ({ enabled: true, running: false, port: 2022, error: 'Port belegt' }), firewall: async () => ({ supported: true, rules: [{ present: false, port: 25565, protocol: 'TCP' }] }) })
    expect(st(r, 'disk')).toBe('fail'); expect(st(r, 'ram')).toBe('warn'); expect(st(r, 'data')).toBe('fail'); expect(st(r, 'internet')).toBe('fail')
    expect(st(r, 'java-21')).toBe('warn'); expect(st(r, 'port-a')).toBe('fail'); expect(st(r, 'eula-a')).toBe('fail'); expect(st(r, 'ramset-a')).toBe('warn')
    expect(st(r, 'fw-a')).toBe('warn'); expect(st(r, 'playit')).toBe('fail'); expect(st(r, 'sftp')).toBe('fail')
    expect(r.filter((c) => c.status !== 'ok').every((c) => c.detail.length > 10)).toBe(true)
    expect(r.find((c) => c.id === 'disk')?.fix?.kind).toBe('open-cleaner')
  })
  it('läuft ein Server, ist sein Port „in Benutzung“ und kein Fehler', async () => {
    const r = await runDiagnose({ ...base, portFree: async () => false, servers: () => [{ id: 'a', name: 'A', port: 25565, udp: false, running: true, javaMajor: 21, ramMb: 4096, eula: true, proxy: false }] })
    expect(st(r, 'port-a')).toBe('ok')
  })
})
