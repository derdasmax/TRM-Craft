import net from 'node:net'
import { afterEach, describe, expect, it } from 'vitest'
import { SleepServer, readVarInt, writeVarInt } from './smartstart'
import { serverListPing } from './ping'
import { findFreePort } from './ports'

const open: SleepServer[] = []
afterEach(async () => { for (const s of open.splice(0)) await s.close() })
async function freePort() { return findFreePort(31000 + Math.floor(Math.random() * 2000), new Set(), async () => true) }
const pk = (id: number, body: Buffer) => { const p = Buffer.concat([writeVarInt(id), body]); return Buffer.concat([writeVarInt(p.length), p]) }
const s = (t: string) => Buffer.concat([writeVarInt(Buffer.byteLength(t)), Buffer.from(t)])
const handshake = (next: number, port: number) => pk(0, Buffer.concat([writeVarInt(767), s('localhost'), Buffer.from([port >> 8, port & 255]), writeVarInt(next)]))

describe('Smart-Start-Listener', () => {
  it('VarInt rundet', () => { for (const n of [0, 1, 127, 128, 300, 25565, 2097151]) expect(readVarInt(writeVarInt(n))!.value).toBe(n) })

  it('zeigt in der Serverliste „schläft“ und weckt dabei NICHT auf', async () => {
    const port = await freePort(); let woke = 0
    const sl = new SleepServer({ port, host: '127.0.0.1', motd: 'schläft', kickText: 'x', onWake: () => woke++ }); open.push(sl); await sl.listen()
    const r = await serverListPing(port)
    expect(r.version).toBe('TRM-Craft'); expect(r.online).toBe(0)
    expect(woke).toBe(0)
  })

  it('ein Beitrittsversuch weckt auf und zeigt den Hinweis', async () => {
    const port = await freePort(); let woke = 0
    const sl = new SleepServer({ port, host: '127.0.0.1', motd: 'm', kickText: 'wacht auf', onWake: () => woke++ }); open.push(sl); await sl.listen()
    const data = await new Promise<string>((res) => {
      const c = net.connect(port, '127.0.0.1', () => { c.write(handshake(2, port)); c.write(pk(0, Buffer.concat([s('Max'), Buffer.alloc(16)]))) })
      let acc = ''; c.on('data', (d) => (acc += d.toString())); c.on('close', () => res(acc))
    })
    expect(data).toContain('wacht auf'); expect(woke).toBe(1)
  })

  it('Datenmüll stürzt nicht ab; Port ist nach close() wieder frei', async () => {
    const port = await freePort()
    const sl = new SleepServer({ port, host: '127.0.0.1', motd: 'm', kickText: 'k', onWake: () => {} }); await sl.listen()
    await new Promise<void>((res) => { const c = net.connect(port, '127.0.0.1', () => { c.write(Buffer.from([255, 255, 255, 255, 255, 255, 1, 2])); c.on('close', () => res()); c.on('error', () => res()) }) })
    await sl.close()
    const again = new SleepServer({ port, host: '127.0.0.1', motd: 'm', kickText: 'k', onWake: () => {} }); open.push(again); await again.listen()
    expect(again.listening).toBe(true)
  })
})
