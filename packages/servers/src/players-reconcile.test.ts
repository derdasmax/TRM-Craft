import { mkdirSync, mkdtempSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { describe, expect, it } from 'vitest'
import { cleanLine, messageOf, parseListOutput, parseLogLine, ServerProcess } from './process'
import { PacketReader, rconCommand } from './rcon'
import { serverListPing } from './ping'
import { ServerManager } from './manager'

const fakeMc = fileURLToPath(new URL('../test/fake-mc.mjs', import.meta.url))
const waitFor = async (cond: () => boolean, ms = 8000) => { const t = Date.now(); while (!cond()) { if (Date.now() - t > ms) throw new Error('Zeitüberschreitung'); await new Promise((r) => setTimeout(r, 25)) } }

describe('Spieler-Erkennung: Logzeilen in allen gängigen Formaten', () => {
  const join = (n: string) => ({ type: 'join', name: n })
  const leave = (n: string) => ({ type: 'leave', name: n })
  it.each([
    ['Vanilla', '[12:00:01] [Server thread/INFO]: Steve joined the game', join('Steve')],
    ['Paper neu', '[12:00:01 INFO]: Steve joined the game', join('Steve')],
    ['Forge', '[12:00:01] [Server thread/INFO] [net.minecraft.server.dedicated.DedicatedServer/]: Steve joined the game', join('Steve')],
    ['NeoForge', '[12:00:01] [Server thread/INFO] [net.minecraft.server.players.PlayerList/]: Steve joined the game', join('Steve')],
    ['Fabric/Quilt mit Quelle', '[12:00:01] [Server thread/INFO] (Minecraft) Steve joined the game', join('Steve')],
    ['ANSI am Ende', '[12:00:01 INFO]: Steve joined the game\x1b[m', join('Steve')],
    ['ANSI am Anfang', '\x1b[32m[12:00:01 INFO]: Steve joined the game', join('Steve')],
    ['ANSI um alles', '\x1b[1;33m[12:00:01 INFO]: Steve left the game\x1b[0m', leave('Steve')],
    ['Punkt am Ende (Plugins)', '[12:00:01 INFO]: Steve joined the game.', join('Steve')],
    ['Farbcode im Text', '[12:00:01 INFO]: §eSteve joined the game', join('Steve')],
    ['Floodgate-Präfix', '[12:00:01 INFO]: .Steve joined the game', join('.Steve')],
    ['Floodgate mit Leerzeichen', '[12:00:01 INFO]: .Steve Smith joined the game', join('.Steve Smith')],
    ['Verlassen', '[12:00:01 INFO]: Steve left the game', leave('Steve')],
    ['Bedrock verbunden', '[2025-01-01 12:00:01:000 INFO] Player connected: Steve Smith, xuid: 2535', join('Steve Smith')],
    ['Bedrock gespawnt', '[2025-01-01 12:00:01:000 INFO] Player Spawned: Steve Smith xuid: 2535, pfid: 12', join('Steve Smith')],
    ['Bedrock getrennt', '[2025-01-01 12:00:02:000 INFO] Player disconnected: Steve Smith, xuid: 2535', leave('Steve Smith')],
  ])('%s', (_n, line, want) => { expect(parseLogLine(line)).toEqual(want) })
  it('lässt Chat und fremde Zeilen in Ruhe', () => {
    expect(parseLogLine('[12:00:03] [Server thread/INFO]: <Steve> Steve joined the game')).toBeNull()
    expect(parseLogLine('[12:00:03 INFO]: [Essentials] Bob joined the game')).toBeNull()
    expect(parseLogLine('[12:00:03 INFO]: Steve lost connection: Timed out')).toBeNull()
    expect(parseLogLine('[12:00:03 INFO]: UUID of player Steve is 123')).toBeNull()
  })
  it('erkennt „Done“ in allen Formaten (Fabric bleibt nicht auf „Startet“)', () => {
    for (const l of ['[12:00:01] [Server thread/INFO]: Done (3.2s)! For help, type "help"', '[12:00:01] [Server thread/INFO] (Minecraft) Done (3.2s)! For help, type "help"', '[12:00:01 INFO]: Done (3,2s)! For help', '[2025-01-01 12:00:01:000 INFO] Server started.']) expect(parseLogLine(l)).toEqual({ type: 'done' })
  })
  it('bereinigt Steuer- und Farbcodes', () => {
    expect(cleanLine('\x1b[31mRot\x1b[0m §aGrün')).toBe('Rot Grün')
    expect(messageOf('[12:00:01 INFO]: Hallo: Welt')).toBe('Hallo: Welt')
  })
})

describe('Spieler-Erkennung: Abgleich mit dem echten Stand', () => {
  it('liest die Ausgabe von „list“ (Java und Bedrock)', () => {
    expect(parseListOutput('There are 2 of a max of 20 players online: Steve, §aAlex')).toEqual({ online: 2, names: ['Steve', 'Alex'] })
    expect(parseListOutput('There are 0 of a max of 20 players online: ')).toEqual({ online: 0, names: [] })
    expect(parseListOutput('There are 2/30 players online:\nSteve Smith, Bob')).toEqual({ online: 2, names: ['Steve Smith', 'Bob'] })
    expect(parseListOutput('Unknown command')).toBeNull()
  })
  it('ServerProcess.setPlayers meldet nur echte Änderungen', () => {
    const p = new ServerProcess(); const seen: string[][] = []
    p.on('players', (l) => seen.push(l))
    expect(p.setPlayers(['A', 'B'])).toBe(true)
    expect(p.setPlayers(['B', 'A'])).toBe(false)
    expect(p.setPlayers([])).toBe(true)
    expect(seen).toEqual([['A', 'B'], []])
  })
  it('zerstört keine Mehrbyte-Zeichen an Block-Grenzen (je Strom ein Dekoder)', () => {
    const buf = Buffer.from('[12:00:01 INFO]: Zoë joined the game\n', 'utf8')
    const cut = buf.indexOf(0xc3) + 1 // mitten im „ë“
    const p = new ServerProcess() as unknown as { onData: (s: string) => void; players: Set<string> }
    // Nachbau von start(): Dekoder je Strom
    const dec = new (require('node:string_decoder').StringDecoder)('utf8')
    p.onData(dec.write(buf.subarray(0, cut))); p.onData(dec.write(buf.subarray(cut)))
    expect([...p.players]).toEqual(['Zoë'])
  })
  it('RCON: liest Pakete, auch wenn sie in Stücken ankommen', () => {
    const r = new PacketReader()
    const b = Buffer.from('hallo'); const pk = Buffer.alloc(14 + b.length); pk.writeInt32LE(10 + b.length, 0); pk.writeInt32LE(7, 4); pk.writeInt32LE(0, 8); b.copy(pk, 12)
    expect(r.push(pk.subarray(0, 6))).toEqual([]); expect(r.push(pk.subarray(6))).toEqual([{ id: 7, type: 0, body: 'hallo' }])
  })

  it('Ersatz-Server: RCON, Ping und Abgleich der Liste ohne Logzeilen', { timeout: 30_000 }, async () => {
    const dataDir = mkdtempSync(join(tmpdir(), 'trm-rc-'))
    const events: [string, unknown][] = []
    const m = new ServerManager({
      dataDir, emit: (e, p) => events.push([e, p]), ensureJavaImpl: async () => 'java', portCheck: async () => true,
      downloadImpl: async (o) => { mkdirSync(join(o.dest, '..'), { recursive: true }); writeFileSync(o.dest, 'jar') },
      launcher: (_r, _j, dir) => ({ command: process.execPath, args: [fakeMc], cwd: dir, env: { ...process.env, FAKE_STYLE: 'fabric' } }),
      fetchImpl: (async (input: string | URL | Request) => { const u = String(input); if (u.includes('version_manifest')) return new Response(JSON.stringify({ latest: { release: '1.21.4', snapshot: 'x' }, versions: [{ id: '1.21.4', type: 'release', url: 'https://piston-meta.mojang.com/v.json', releaseTime: '2024-12-03T00:00:00+00:00' }] })); if (u.endsWith('/v.json')) return new Response(JSON.stringify({ id: '1.21.4', downloads: { server: { url: 'https://piston-data.mojang.com/s.jar', sha1: 'a', size: 1 } }, javaVersion: { majorVersion: 21 } })); return new Response('{}', { status: 404 }) }) as typeof fetch,
    })
    const r = await m.create('t', { name: 'Ersatz', loader: 'vanilla', mcVersion: '1.21.4', ramMb: 1024, acceptEula: true, port: 43000 + Math.floor(Math.random() * 2000) })
    const dir = m.serverDir(r.id)
    await m.start(r.id)
    try {
    await waitFor(() => m.statusOf(r.id) === 'running') // Fabric-Format: „Done“ wird erkannt
    // RCON ist lokal und mit Passwort eingeschaltet
    const props = Object.fromEntries(require('node:fs').readFileSync(join(dir, 'server.properties'), 'utf8').split('\n').filter((l: string) => l.includes('=')).map((l: string) => l.split('=')))
    expect(props['enable-rcon']).toBe('true'); expect(String(props['rcon.password']).length).toBeGreaterThanOrEqual(20)
    await expect(rconCommand(Number(props['rcon.port']), 'falsch', 'list')).rejects.toThrow(/Passwort/)
    // Spieler joinen OHNE Logzeile (z. B. angepasste Meldung): Der Abgleich findet sie trotzdem
    writeFileSync(join(dir, 'players.txt'), 'Steve, .Alex Neu')
    await m.reconcilePlayers()
    expect(m.view(r.id).players.sort()).toEqual(['.Alex Neu', 'Steve'])
    const ping = await serverListPing(r.port)
    expect(ping).toMatchObject({ online: 2, max: 20 })
    // Spieler gehen weg: Abgleich entfernt sie (auch wenn „left the game“ nie im Log stand)
    writeFileSync(join(dir, 'players.txt'), 'Steve')
    await new Promise((res) => setTimeout(res, 2600))
    await m.reconcilePlayers()
    expect(m.view(r.id).players).toEqual(['Steve'])
    writeFileSync(join(dir, 'players.txt'), '')
    await m.reconcilePlayers()
    expect(m.view(r.id).players).toEqual([])
    // Konsole bleibt frei von RCON-Verbindungsmeldungen, Join-Logzeile funktioniert zusätzlich sofort
    m.command(r.id, 'join Bob')
    await waitFor(() => m.view(r.id).players.includes('Bob'))
    } finally { await m.kill(r.id) }
    expect(m.view(r.id).players).toEqual([])
  })
})
