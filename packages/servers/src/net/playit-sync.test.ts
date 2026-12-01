import { mkdtempSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { describe, expect, it } from 'vitest'
import type { TunnelState } from '@trm/core'
import { explainCreateError, PlayitTunnel, type WantedTunnel } from './tunnel'

const SFTP: WantedTunnel = { key: 'sftp', name: 'TRM-Craft SFTP', kind: 'tcp', localPort: 2022, proxyProtocol: true }
const JAVA: WantedTunnel = { key: 'java:s-0001', name: 'TRM-Craft Java Survival', kind: 'minecraft-java', localPort: 25565 }
const BEDROCK: WantedTunnel = { key: 'bedrock:s-0001', name: 'TRM-Craft Bedrock Survival', kind: 'minecraft-bedrock', localPort: 19132 }

interface Remote { name: string; display_address: string; port_type: string; tunnel_type: string | null }
/** Ein künstliches playit.gg: merkt sich Tunnel, beantwortet rundata und create. */
function fakePlayit(opt: { failCreate?: string; rejectProxy?: boolean } = {}) {
  const tunnels: Remote[] = []
  const calls: { path: string; body: Record<string, unknown>; auth: string }[] = []
  const fetchImpl = (async (url: string, init: { body: string; headers: Record<string, string | undefined> }) => {
    const path = new URL(url).pathname
    const body = JSON.parse(init.body)
    calls.push({ path, body, auth: init.headers.authorization ?? '' })
    const reply = (status: string, data: unknown) => ({ ok: true, status: 200, json: async () => ({ status, data }) })
    if (path === '/v1/agents/rundata') return reply('success', { agent_id: 'agent-1', tunnels, pending: [] })
    if (path === '/tunnels/create') {
      if (opt.failCreate) return reply('fail', opt.failCreate)
      if (opt.rejectProxy && body.proxy_protocol) return reply('fail', 'InvalidOrigin')
      const n = tunnels.length + 1
      tunnels.push({ name: body.name, display_address: String(body.tunnel_type ? `host${n}.joinmc.link` : `abc${n}.gl.at.ply.gg:${12000 + n}`), port_type: body.port_type, tunnel_type: body.tunnel_type })
      return reply('success', { id: `t-${n}` })
    }
    return { ok: false, status: 404, json: async () => ({}) }
  }) as never
  return { fetchImpl, calls, tunnels }
}

function setup(fake: ReturnType<typeof fakePlayit>, extra: Partial<ConstructorParameters<typeof PlayitTunnel>[0]> = {}) {
  const dir = mkdtempSync(join(tmpdir(), 'trm-playit-'))
  const secretFile = join(dir, 'playit.toml')
  writeFileSync(secretFile, 'secret_key = "abcdef0123456789"\n')
  const stored: { v: string | null } = { v: null }
  const states: TunnelState[] = []
  const t = new PlayitTunnel({ dir, secretFile, fetchImpl: fake.fetchImpl, emit: (s) => states.push(s), command: () => ({ cmd: process.execPath, args: ['-e', 'setInterval(()=>{},1000)'] }), vault: { get: () => stored.v, set: (v) => { stored.v = v } }, ...extra })
  return { t, stored, states, dir }
}

describe('playit.gg: Tunnel anlegen', () => {
  it('legt SFTP (TCP), Java und Bedrock an und liefert die Adressen', async () => {
    const fake = fakePlayit(); const { t } = setup(fake)
    t.setWanted([SFTP, JAVA, BEDROCK])
    await t.refresh()
    const entries = t.state.tunnels!
    expect(entries.map((e) => [e.key, e.status])).toEqual([['sftp', 'ok'], ['java:s-0001', 'ok'], ['bedrock:s-0001', 'ok']])
    expect(entries[0]!.address).toMatch(/^abc1\.gl\.at\.ply\.gg:12001$/)
    expect(entries[1]!.address).toBe('host2.joinmc.link')
    const creates = fake.calls.filter((c) => c.path === '/tunnels/create').map((c) => c.body)
    expect(creates[0]).toMatchObject({ name: 'TRM-Craft SFTP', tunnel_type: null, port_type: 'tcp', port_count: 1, enabled: true, proxy_protocol: 'proxy-protocol-v2', origin: { type: 'agent', data: { agent_id: 'agent-1', local_ip: '127.0.0.1', local_port: 2022 } } })
    expect(creates[1]).toMatchObject({ tunnel_type: 'minecraft-java', port_type: 'tcp', origin: { data: { local_port: 25565 } } })
    expect(creates[2]).toMatchObject({ tunnel_type: 'minecraft-bedrock', port_type: 'udp', origin: { data: { local_port: 19132 } } })
  })
  it('legt einen vorhandenen Tunnel nicht doppelt an', async () => {
    const fake = fakePlayit(); const { t } = setup(fake)
    t.setWanted([SFTP]); await t.refresh(); await t.refresh(); await t.refresh()
    expect(fake.calls.filter((c) => c.path === '/tunnels/create')).toHaveLength(1)
    // Neu gestartet (neues Objekt), Tunnel gibt es schon bei playit: wiederverwenden
    const again = setup(fake)
    again.t.setWanted([SFTP]); await again.t.refresh()
    expect(fake.calls.filter((c) => c.path === '/tunnels/create')).toHaveLength(1)
    expect(again.t.state.tunnels![0]).toMatchObject({ status: 'ok' })
  })
  it('meldet fehlendes Premium klar und versucht es nicht in Dauerschleife', async () => {
    const fake = fakePlayit({ failCreate: 'RequiresPlayitPremium' }); const { t } = setup(fake)
    t.setWanted([SFTP]); await t.refresh(); await t.refresh(); await t.refresh()
    expect(t.state.tunnels![0]).toMatchObject({ status: 'needs-premium', message: expect.stringMatching(/Premium.*Tailscale/s) })
    expect(fake.calls.filter((c) => c.path === '/tunnels/create')).toHaveLength(1)
    t.retryTunnels(); await t.refresh()
    expect(fake.calls.filter((c) => c.path === '/tunnels/create')).toHaveLength(2)
  })
  it('legt den Tunnel ohne PROXY-Protokoll an, wenn playit die Einstellung ablehnt', async () => {
    const fake = fakePlayit({ rejectProxy: true }); const { t } = setup(fake)
    t.setWanted([SFTP]); await t.refresh()
    expect(t.state.tunnels![0]).toMatchObject({ status: 'ok' })
    expect(fake.calls.filter((c) => c.path === '/tunnels/create').map((c) => c.body.proxy_protocol)).toEqual(['proxy-protocol-v2', null])
  })
  it('sichert den Agent-Schlüssel verschlüsselt im Schlüsselspeicher und nutzt ihn für die API', async () => {
    const fake = fakePlayit(); const { t, stored } = setup(fake)
    t.setWanted([SFTP]); await t.refresh()
    expect(stored.v).toBe('abcdef0123456789')
    expect(fake.calls.every((c) => c.auth === 'Agent-Key abcdef0123456789')).toBe(true)
    expect(JSON.stringify(t.state)).not.toContain('abcdef0123456789')
  })
  it('wartet ohne Schlüssel auf die Bestätigung im Browser (kein Fehler, keine Anfrage)', async () => {
    const fake = fakePlayit(); const { t, dir } = setup(fake, { secretFile: join(tmpdirFor(), 'gibtsnicht.toml') })
    void dir
    t.setWanted([SFTP]); await t.refresh()
    expect(fake.calls).toHaveLength(0)
    expect(t.state.tunnels![0]).toMatchObject({ status: 'pending' })
  })
  it('entfernt Einträge für Tunnel, die nicht mehr gewünscht sind', async () => {
    const fake = fakePlayit(); const { t } = setup(fake)
    t.setWanted([SFTP, JAVA]); await t.refresh()
    t.setWanted([JAVA])
    expect(t.state.tunnels!.map((e) => e.key)).toEqual(['java:s-0001'])
  })
})

function tmpdirFor() { return mkdtempSync(join(tmpdir(), 'trm-playit-none-')) }

describe('playit.gg: Fehlertexte', () => {
  it('übersetzt API-Codes', () => {
    expect(explainCreateError('RequiresPlayitPremium').status).toBe('needs-premium')
    expect(explainCreateError('RequiresVerifiedAccount').message).toMatch(/E-Mail/)
    expect(explainCreateError('Other')).toMatchObject({ status: 'error', message: expect.stringContaining('Other') })
  })
})

describe('playit.gg: Agent läuft dauerhaft', () => {
  it('startet den Agenten nach einem Absturz automatisch neu und öffnet den Verbindungslink nur einmal', async () => {
    const dir = mkdtempSync(join(tmpdir(), 'trm-playit-'))
    const script = join(dir, 'agent.mjs')
    writeFileSync(script, "console.log('Open https://playit.gg/claim/abc123 now'); setTimeout(() => process.exit(1), 60)")
    const opened: string[] = []
    let starts = 0
    const t = new PlayitTunnel({ dir, emit: () => {}, restartDelays: [30], openUrl: (u) => opened.push(u), secretFile: join(dir, 'x.toml'), command: () => { starts++; return { cmd: process.execPath, args: [script] } } })
    await t.start()
    for (let i = 0; i < 100 && starts < 3; i++) await new Promise((r) => setTimeout(r, 50))
    t.stop()
    expect(starts).toBeGreaterThanOrEqual(3)
    expect(opened).toEqual(['https://playit.gg/claim/abc123'])
    expect(t.state.status).toBe('stopped')
    const before = starts
    await new Promise((r) => setTimeout(r, 200))
    expect(starts).toBe(before) // nach dem Stoppen kein Neustart mehr
  })
})
