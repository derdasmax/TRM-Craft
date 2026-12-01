import { connect } from 'node:net'

const varint = (n: number) => { const out: number[] = []; do { let b = n & 0x7f; n >>>= 7; if (n) b |= 0x80; out.push(b) } while (n); return Buffer.from(out) }
const frame = (payload: Buffer) => Buffer.concat([varint(payload.length), payload])

function readVarint(buf: Buffer, at: number): { value: number; next: number } | null {
  let v = 0
  for (let i = 0; i < 5; i++) {
    if (at + i >= buf.length) return null
    const b = buf[at + i]!
    v |= (b & 0x7f) << (7 * i)
    if (!(b & 0x80)) return { value: v, next: at + i + 1 }
  }
  throw new Error('Ungültige Antwort')
}

export interface PingResult { online: number; max: number; sample: string[]; version?: string }

/** Minecraft „Server List Ping“ (Java Edition ab 1.7): liefert die Spielerzahl, ohne Anmeldung. */
export function serverListPing(port: number, host = '127.0.0.1', timeoutMs = 3000): Promise<PingResult> {
  return new Promise((resolve, reject) => {
    const sock = connect({ host, port })
    let buf = Buffer.alloc(0)
    const timer = setTimeout(() => done(new Error('Ping: Zeitüberschreitung')), timeoutMs)
    function done(err?: Error, v?: PingResult) { clearTimeout(timer); sock.destroy(); err ? reject(err) : resolve(v!) }
    sock.on('error', (e) => done(e))
    sock.on('connect', () => {
      const h = Buffer.concat([varint(0), varint(765), frame(Buffer.from(host)).subarray(0), Buffer.alloc(2), varint(1)])
      // Handshake: Paket-ID 0, Protokoll, Host (String), Port (UShort), Nächster Zustand 1
      const hs = Buffer.concat([varint(0), varint(765), varint(Buffer.byteLength(host)), Buffer.from(host), Buffer.from([(port >> 8) & 0xff, port & 0xff]), varint(1)])
      void h
      sock.write(Buffer.concat([frame(hs), frame(varint(0))]))
    })
    sock.on('data', (d) => {
      buf = Buffer.concat([buf, d])
      try {
        const len = readVarint(buf, 0); if (!len) return
        if (buf.length < len.next + len.value) return
        const id = readVarint(buf, len.next)!
        const strLen = readVarint(buf, id.next); if (!strLen) return
        const text = buf.subarray(strLen.next, strLen.next + strLen.value).toString('utf8')
        if (Buffer.byteLength(text) < strLen.value) return
        const j = JSON.parse(text) as { players?: { online?: number; max?: number; sample?: { name?: string }[] }; version?: { name?: string } }
        done(undefined, { online: j.players?.online ?? 0, max: j.players?.max ?? 0, sample: (j.players?.sample ?? []).map((s) => s.name ?? '').filter(Boolean), version: j.version?.name })
      } catch (e) { done(e as Error) }
    })
  })
}
