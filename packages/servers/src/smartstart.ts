import net from 'node:net'

/**
 * Smart-Start: Solange ein Java-Server schläft, belegt dieser winzige Listener seinen Port.
 * Er spricht gerade so viel vom Minecraft-Protokoll, dass die Serverliste „schläft – verbinde dich zum Wecken“ zeigt.
 * Ein Beitrittsversuch weckt den Server (und der Spieler sieht, dass er gleich neu verbinden soll).
 */

export function writeVarInt(n: number): Buffer {
  const out: number[] = []
  let v = n >>> 0
  do { let b = v & 0x7f; v >>>= 7; if (v) b |= 0x80; out.push(b) } while (v)
  return Buffer.from(out)
}
/** Liest einen VarInt; null, falls noch nicht genug Daten da sind. */
export function readVarInt(buf: Buffer, at = 0): { value: number; size: number } | null {
  let value = 0
  for (let i = 0; i < 5; i++) {
    if (at + i >= buf.length) return null
    const b = buf[at + i]!
    value |= (b & 0x7f) << (7 * i)
    if (!(b & 0x80)) return { value, size: i + 1 }
  }
  throw new Error('VarInt zu lang')
}
const packet = (id: number, body: Buffer) => { const p = Buffer.concat([writeVarInt(id), body]); return Buffer.concat([writeVarInt(p.length), p]) }
const str = (s: string) => { const b = Buffer.from(s, 'utf8'); return Buffer.concat([writeVarInt(b.length), b]) }

export interface SleepOptions { port: number; motd: string; kickText: string; onWake: () => void; host?: string }

export class SleepServer {
  private srv: net.Server | null = null
  private readonly sockets = new Set<net.Socket>()
  constructor(private readonly o: SleepOptions) {}

  get listening(): boolean { return !!this.srv?.listening }

  listen(): Promise<void> {
    return new Promise((resolve, reject) => {
      const srv = net.createServer((s) => this.handle(s))
      srv.once('error', reject)
      srv.listen(this.o.port, this.o.host ?? '0.0.0.0', () => { srv.off('error', reject); srv.on('error', () => {}); this.srv = srv; resolve() })
    })
  }

  close(): Promise<void> {
    for (const s of this.sockets) s.destroy()
    this.sockets.clear()
    const srv = this.srv; this.srv = null
    return new Promise((r) => (srv ? srv.close(() => r()) : r()))
  }

  private handle(s: net.Socket) {
    this.sockets.add(s); s.setTimeout(8000, () => s.destroy()); s.on('close', () => this.sockets.delete(s)); s.on('error', () => {})
    let buf = Buffer.alloc(0); let state = 0 // 0 Handshake, 1 Status, 2 Login
    s.on('data', (d) => {
      buf = Buffer.concat([buf, d]); if (buf.length > 4096) return s.destroy()
      try {
        for (;;) {
          const len = readVarInt(buf); if (!len || buf.length < len.size + len.value) return
          const body = buf.subarray(len.size, len.size + len.value); buf = buf.subarray(len.size + len.value)
          const id = readVarInt(body); if (!id) return
          const rest = body.subarray(id.size)
          if (state === 0 && id.value === 0) {
            const pv = readVarInt(rest)!; const sl = readVarInt(rest, pv.size)!
            const next = readVarInt(rest, pv.size + sl.size + sl.value + 2)
            state = next?.value === 1 ? 1 : 2
          } else if (state === 1 && id.value === 0) {
            s.write(packet(0, str(JSON.stringify({ version: { name: 'TRM-Craft', protocol: -1 }, players: { max: 0, online: 0 }, description: { text: this.o.motd } }))))
          } else if (state === 1 && id.value === 1) {
            s.write(packet(1, rest.subarray(0, 8))); s.end()
          } else if (state === 2 && id.value === 0) {
            s.write(packet(0, str(JSON.stringify({ text: this.o.kickText })))); s.end()
            this.o.onWake()
          } else return s.destroy()
        }
      } catch { s.destroy() }
    })
  }
}
